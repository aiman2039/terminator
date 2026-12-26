//! The active generation's relay gateway: one relay socket, one computer
//! identity, and phone access to every live generation. Session, notice and
//! stream operations route to the generation that owns them over local IPC.
mod notices;
mod terminal;

use std::sync::Arc;

use terminator_core::remote_relay::{
    GatewayCall, GatewayCaller, GatewayOp, GatewayOut, GatewayReply,
};
use terminator_core::{Paths, Request, Response as CoreResponse};

use super::terminal::Caller;
use crate::server::{Shared, relock};

pub(crate) use notices::{NoticeCaller, all_notices, notice_op};
pub(crate) use terminal::{all_gone, input, peer_gone, review_op, stop, terminal_op, tick};

#[derive(Clone)]
pub(super) struct Target {
    pub(super) key: String,
    pub(super) paths: Option<Paths>,
    pub(super) local: bool,
}

pub(super) fn local_key(shared: &Shared) -> String {
    let generation = relock(&shared.state).generation.clone();
    if generation.is_empty() {
        "local".to_owned()
    } else {
        generation
    }
}

pub(super) fn local_target(shared: &Shared) -> Target {
    Target {
        key: local_key(shared),
        paths: None,
        local: true,
    }
}

pub(super) fn live_targets(shared: &Arc<Shared>) -> Vec<Target> {
    let Some(root) = &shared.catalog_paths else {
        return vec![local_target(shared)];
    };
    let Ok(catalog) = terminator_core::generations::Catalog::open(root) else {
        return vec![local_target(shared)];
    };
    let own = local_key(shared);
    let Ok(owners) = catalog.generations() else {
        return vec![local_target(shared)];
    };
    let targets: Vec<Target> = owners
        .into_iter()
        .filter(|g| {
            matches!(
                g.status,
                terminator_core::generations::Status::Active
                    | terminator_core::generations::Status::Draining
            )
        })
        .map(|g| {
            let local = g.id == own;
            let paths = (!local).then(|| g.paths());
            Target {
                paths,
                key: g.id,
                local,
            }
        })
        .collect();
    if targets.is_empty() {
        vec![local_target(shared)]
    } else {
        targets
    }
}

pub(super) fn target_from_paths(shared: &Arc<Shared>, paths: &Paths) -> Option<Target> {
    let Some(root) = &shared.catalog_paths else {
        return Some(local_target(shared));
    };
    let catalog = terminator_core::generations::Catalog::open(root).ok()?;
    catalog
        .generations()
        .ok()?
        .into_iter()
        .find(|g| {
            g.data == paths.data
                && matches!(
                    g.status,
                    terminator_core::generations::Status::Active
                        | terminator_core::generations::Status::Draining
                )
        })
        .map(|g| {
            let paths = Some(g.paths());
            Target {
                local: g.id == relock(&shared.state).generation,
                key: g.id,
                paths,
            }
        })
}

pub(super) fn target_by_key(shared: &Arc<Shared>, key: &str) -> Option<Target> {
    if key == local_key(shared) || key == "local" {
        return Some(local_target(shared));
    }
    let root = shared.catalog_paths.as_ref()?;
    let catalog = terminator_core::generations::Catalog::open(root).ok()?;
    catalog
        .generations()
        .ok()?
        .into_iter()
        .find(|g| {
            g.id == key
                && matches!(
                    g.status,
                    terminator_core::generations::Status::Active
                        | terminator_core::generations::Status::Draining
                )
        })
        .map(|g| {
            let paths = Some(g.paths());
            Target {
                local: false,
                key: g.id,
                paths,
            }
        })
}

pub(super) fn call_target(
    shared: &Arc<Shared>,
    target: &Target,
    call: GatewayCall,
) -> anyhow::Result<GatewayReply> {
    if target.local {
        return super::bridge::handle(shared, call);
    }
    let paths = target
        .paths
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Relay owner has no endpoint"))?;
    match terminator_core::rpc(paths, Request::RelayGateway(Box::new(call)))? {
        CoreResponse::RelayGateway(reply) => Ok(*reply),
        _ => anyhow::bail!("Unexpected relay owner reply"),
    }
}

/// Offers a push notice raised by a draining generation to the active owner.
/// The active generation's bridge queues it; other draining generations
/// ignore it. Best effort: a missing active generation loses only the early
/// push, never the notice itself.
pub(crate) fn forward_push_notice(
    shared: &Shared,
    notice: terminator_relay_proto::app::NoticeItem,
) {
    let Some(root) = &shared.catalog_paths else {
        return;
    };
    let Ok(catalog) = terminator_core::generations::Catalog::open(root) else {
        return;
    };
    let Ok(owners) = catalog.generations() else {
        return;
    };
    let own = local_key(shared);
    for generation in owners {
        if generation.id == own || generation.status != terminator_core::generations::Status::Active
        {
            continue;
        }
        let call = base_call(GatewayOp::PushNotice {
            notice: notice.clone(),
        });
        let paths = generation.paths();
        let _ = terminator_core::rpc(
            &paths,
            terminator_core::Request::RelayGateway(Box::new(call)),
        );
    }
}

pub(super) fn base_call(op: GatewayOp) -> GatewayCall {
    GatewayCall {
        caller: GatewayCaller::default(),
        include_text: false,
        terminal: false,
        room: String::new(),
        now_ms: 0,
        deadline_ms: 0,
        preferred_stream: None,
        op,
    }
}

pub(super) fn caller_of(caller: Caller<'_>) -> GatewayCaller {
    GatewayCaller {
        peer: caller.peer,
        device: caller.device.to_owned(),
        h: caller.h.to_vec(),
        name: String::new(),
    }
}

pub(super) fn make_call(
    caller: Caller<'_>,
    (include_text, terminal, room, now_ms): (bool, bool, &str, u64),
    preferred_stream: Option<u32>,
    op: GatewayOp,
) -> GatewayCall {
    GatewayCall {
        caller: caller_of(caller),
        include_text,
        terminal,
        room: room.to_owned(),
        now_ms,
        deadline_ms: 0,
        preferred_stream,
        op,
    }
}

pub(super) fn remember_stream(shared: &Arc<Shared>, stream: u32, target: &Target) {
    relock(&shared.remote_relay.stream_owners).insert(stream, target.key.clone());
}

pub(super) fn forget_stream(shared: &Arc<Shared>, stream: u32) {
    relock(&shared.remote_relay.stream_owners).remove(&stream);
}

fn broadcast_review_op(shared: &Arc<Shared>, op: GatewayOp) {
    for target in live_targets(shared) {
        let call = base_call(op.clone());
        let _ = call_target(shared, &target, call);
    }
}

/// Cancels one review request in every live generation's worker.
pub(crate) fn review_cancel(shared: &Arc<Shared>, peer: [u8; 16], h: &[u8], request: u64) {
    broadcast_review_op(
        shared,
        GatewayOp::ReviewCancel {
            peer,
            h: h.to_vec(),
            request,
        },
    );
}

/// Cancels every review job in every live generation.
pub(crate) fn cancel_all_reviews(shared: &Arc<Shared>) {
    broadcast_review_op(shared, GatewayOp::ReviewCancelAll);
}

/// Cancels one device's review jobs in every live generation.
pub(crate) fn cancel_device_reviews(shared: &Arc<Shared>, device: &str) {
    broadcast_review_op(
        shared,
        GatewayOp::ReviewCancelDevice {
            device: device.to_owned(),
        },
    );
}

/// Restores frames an owner produced during a bookkeeping call so the next
/// tick flushes them to the phone.
///
/// Locks `shared.remote_relay.hub`; never call while holding `hub`, `state`,
/// or `stream_owners`.
pub(crate) fn preserve_out(shared: &Shared, out: Vec<GatewayOut>) {
    if !out.is_empty() {
        relock(&shared.remote_relay.hub).requeue_out(out);
    }
}

pub(super) fn target_for_stream(shared: &Arc<Shared>, stream: u32) -> Option<Target> {
    let key = relock(&shared.remote_relay.stream_owners)
        .get(&stream)
        .cloned();
    if let Some(key) = key
        && let Some(target) = target_by_key(shared, &key)
    {
        return Some(target);
    }
    for target in live_targets(shared) {
        let call = base_call(GatewayOp::HasStream { stream });
        if let Ok(reply) = call_target(shared, &target, call) {
            let has_stream = reply.has_stream;
            preserve_out(shared, reply.out);
            if has_stream {
                remember_stream(shared, stream, &target);
                return Some(target);
            }
        }
    }
    None
}
