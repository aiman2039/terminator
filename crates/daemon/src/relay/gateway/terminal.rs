//! Terminal and chat operations across live owners.
use std::sync::Arc;

use terminator_core::Request;
use terminator_core::remote_relay::{GatewayOp, GatewayOut, GatewayReply};
use terminator_relay_proto::app::{PhoneOp, Response as PhoneResponse, error_code};
use terminator_relay_proto::term::HostsInfo;

use super::{
    Target, base_call, call_target, forget_stream, live_targets, local_target, make_call,
    remember_stream, target_for_stream, target_from_paths,
};
use crate::relay::terminal::Caller;
use crate::server::{Shared, relock};

fn session_target(shared: &Arc<Shared>, session: &str) -> Option<Target> {
    let Some(root) = &shared.catalog_paths else {
        return Some(local_target(shared));
    };
    if !terminator_core::generations::exists(root) {
        return Some(local_target(shared));
    }
    let request = Request::Screen {
        session: session.to_owned(),
    };
    let paths = terminator_core::generations::owner_for(root, &request).ok()?;
    target_from_paths(shared, &paths)
}

fn stream_of_op(op: &PhoneOp) -> Option<u32> {
    match op {
        PhoneOp::Resume { stream, .. }
        | PhoneOp::TermAck { stream, .. }
        | PhoneOp::TermPause { stream }
        | PhoneOp::TermUnpause { stream }
        | PhoneOp::TermClose { stream }
        | PhoneOp::TermResize { stream, .. }
        | PhoneOp::TermPaste { stream, .. } => Some(*stream),
        PhoneOp::ChatClose { chat } | PhoneOp::ChatSend { chat, .. } => Some(*chat),
        _ => None,
    }
}

fn session_of_op(op: &PhoneOp) -> Option<&str> {
    match op {
        PhoneOp::TermOpen { session, .. } | PhoneOp::ChatOpen { session, .. } => Some(session),
        _ => None,
    }
}

fn is_terminal(op: &PhoneOp) -> bool {
    matches!(
        op,
        PhoneOp::HostsInfo
            | PhoneOp::TermOpen { .. }
            | PhoneOp::Resume { .. }
            | PhoneOp::TermAck { .. }
            | PhoneOp::TermPause { .. }
            | PhoneOp::TermUnpause { .. }
            | PhoneOp::TermClose { .. }
            | PhoneOp::TermResize { .. }
            | PhoneOp::TermPaste { .. }
            | PhoneOp::TermCreate { .. }
            | PhoneOp::ProjectAdd { .. }
            | PhoneOp::ChatOpen { .. }
            | PhoneOp::ChatClose { .. }
            | PhoneOp::ChatSend { .. }
    ) || crate::relay::review::is_review(op)
}

/// A review worker calls this with a deadline; regular terminal requests use
/// `terminal_op`.
pub(crate) fn review_op(
    shared: &Arc<Shared>,
    caller: Caller<'_>,
    ctx: (bool, bool, &str, u64),
    (id, op, deadline_ms): (u64, PhoneOp, u64),
) -> Option<GatewayReply> {
    terminal_op_with(shared, caller, ctx, (id, op, deadline_ms))
}

/// Handles a terminal or chat phone operation. `None` means the operation is
/// not a terminal/chat operation.
pub(crate) fn terminal_op(
    shared: &Arc<Shared>,
    caller: Caller<'_>,
    ctx: (bool, bool, &str, u64),
    (id, op): (u64, PhoneOp),
) -> Option<GatewayReply> {
    terminal_op_with(shared, caller, ctx, (id, op, 0))
}

enum ReviewTarget {
    Owner(Target),
    /// A live generation did not answer `HasProject`: it is older code.
    Unsupported,
    Missing,
}

fn review_target(shared: &Arc<Shared>, project: &str) -> ReviewTarget {
    let mut targets = live_targets(shared);
    targets.sort_by_key(|target| !target.local);
    let mut older = false;
    for target in targets {
        let call = base_call(GatewayOp::HasProject {
            project: project.to_owned(),
        });
        match call_target(shared, &target, call) {
            Ok(reply) if reply.has_project => return ReviewTarget::Owner(target),
            Ok(_) => {}
            Err(_) => older = true,
        }
    }
    if older {
        ReviewTarget::Unsupported
    } else {
        ReviewTarget::Missing
    }
}

fn terminal_op_with(
    shared: &Arc<Shared>,
    caller: Caller<'_>,
    ctx: (bool, bool, &str, u64),
    (id, op, deadline_ms): (u64, PhoneOp, u64),
) -> Option<GatewayReply> {
    if matches!(op, PhoneOp::HostsInfo) {
        return Some(all_hosts(shared, caller, ctx, id));
    }
    if !is_terminal(&op) {
        return None;
    }
    let review_project = crate::relay::review::project_id(&op);
    let route = review_project.map(|project| review_target(shared, project));
    if matches!(route, Some(ReviewTarget::Unsupported)) {
        crate::relay::review::record_refusal(shared, caller.device, error_code::UNSUPPORTED);
        return Some(GatewayReply {
            response: Some(PhoneResponse::failed(
                id,
                error_code::UNSUPPORTED,
                "Review is not available for this project on an older daemon generation.",
            )),
            ..GatewayReply::default()
        });
    }
    let (target, preferred) = if let Some(route) = route {
        let target = match route {
            ReviewTarget::Owner(target) => target,
            ReviewTarget::Unsupported | ReviewTarget::Missing => local_target(shared),
        };
        (target, None)
    } else if let Some(session) = session_of_op(&op) {
        (
            session_target(shared, session).unwrap_or_else(|| local_target(shared)),
            Some(shared.remote_relay.next_stream_id()),
        )
    } else if matches!(op, PhoneOp::TermCreate { .. } | PhoneOp::ProjectAdd { .. }) {
        (local_target(shared), None)
    } else if let Some(stream) = stream_of_op(&op) {
        (
            target_for_stream(shared, stream).unwrap_or_else(|| local_target(shared)),
            None,
        )
    } else {
        (local_target(shared), None)
    };
    let mut call = make_call(
        caller,
        ctx,
        preferred,
        GatewayOp::Phone { id, op: op.clone() },
    );
    if review_project.is_some() {
        call.deadline_ms = deadline_ms;
    }
    let reply = if let Ok(reply) = call_target(shared, &target, call) {
        reply
    } else {
        GatewayReply {
            response: Some(PhoneResponse::error(id, error_code::NOT_FOUND)),
            ..GatewayReply::default()
        }
    };
    if let Some(response) = &reply.response
        && response.ok
        && let Some(opened) = &response.opened
    {
        remember_stream(shared, opened.stream, &target);
    }
    if matches!(op, PhoneOp::TermClose { .. } | PhoneOp::ChatClose { .. })
        && let Some(stream) = stream_of_op(&op)
    {
        forget_stream(shared, stream);
    }
    Some(reply)
}

fn all_hosts(
    shared: &Arc<Shared>,
    caller: Caller<'_>,
    ctx: (bool, bool, &str, u64),
    id: u64,
) -> GatewayReply {
    let mut projects: Vec<terminator_relay_proto::term::ProjectInfo> = Vec::new();
    let mut local_projects: Option<Vec<terminator_relay_proto::term::ProjectInfo>> = None;
    let mut sessions: Vec<terminator_relay_proto::term::SessionInfo> = Vec::new();
    let mut first_error = None;
    let mut any = false;
    let mut done_today: Option<u32> = None;
    let mut local_done: Option<u32> = None;
    let mut out = Vec::new();
    let scope = relock(&shared.remote_relay.store).scope(caller.device);
    for target in live_targets(shared) {
        let call = make_call(
            caller,
            ctx,
            None,
            GatewayOp::Phone {
                id,
                op: PhoneOp::HostsInfo,
            },
        );
        let Ok(reply) = call_target(shared, &target, call) else {
            continue;
        };
        out.extend(reply.out);
        let Some(response) = reply.response else {
            continue;
        };
        if !response.ok {
            first_error.get_or_insert(response);
            continue;
        }
        let Some(hosts) = response.hosts else {
            continue;
        };
        any = true;
        if target.local {
            local_projects = Some(hosts.projects.clone());
            local_done = hosts.done_today;
        }
        // Generations share one hook stream; the local count wins, else
        // the highest one.
        done_today = done_today.max(hosts.done_today);
        for project in hosts.projects {
            if !projects.iter().any(|p| p.id == project.id) {
                projects.push(project);
            }
        }
        for session in hosts.sessions {
            if !sessions.iter().any(|s| s.id == session.id) {
                sessions.push(session);
            }
        }
    }
    let mut reply = GatewayReply {
        out,
        ..GatewayReply::default()
    };
    if !any && first_error.is_some() {
        reply.response = first_error;
        return reply;
    }
    if scope < terminator_core::remote_relay::Scope::View {
        for session in &mut sessions {
            session.activity = None;
        }
    }
    let info = HostsInfo {
        projects: local_projects.unwrap_or(projects),
        sessions,
        scope: scope.wire().to_owned(),
        done_today: local_done.or(done_today),
    };
    reply.response = Some(crate::relay::terminal::host::hosts_response(id, info));
    reply
}

/// Routes one typed-key binary frame to the stream owner.
pub(crate) fn input(
    shared: &Arc<Shared>,
    caller: Caller<'_>,
    ctx: (bool, bool, &str, u64),
    plain: &[u8],
) -> Vec<GatewayOut> {
    let Ok(input) = terminator_relay_proto::term::binary::Input::decode(plain) else {
        return Vec::new();
    };
    let Some(target) = target_for_stream(shared, input.stream) else {
        return Vec::new();
    };
    let call = make_call(
        caller,
        ctx,
        None,
        GatewayOp::Input {
            plain: plain.to_vec(),
        },
    );
    call_target(shared, &target, call)
        .map(|reply| reply.out)
        .unwrap_or_default()
}

fn empty_caller() -> Caller<'static> {
    Caller {
        peer: [0; 16],
        device: "",
        h: &[],
    }
}

/// Ticks all live owners and returns their phone output. Rebuilds the stream
/// owner cache from the replies.
pub(crate) fn tick(shared: &Arc<Shared>, ctx: (bool, bool, &str, u64)) -> (Vec<GatewayOut>, bool) {
    let mut targets = live_targets(shared);
    targets.sort_by_key(|target| !target.local);
    let old = relock(&shared.remote_relay.stream_owners).clone();
    let mut owners = std::collections::HashMap::new();
    let mut out = Vec::new();
    let mut busy = false;
    for target in targets {
        let call = make_call(empty_caller(), ctx, None, GatewayOp::Tick);
        if let Ok(reply) = call_target(shared, &target, call) {
            out.extend(reply.out);
            busy |= reply.busy;
            for stream in reply.streams {
                owners.insert(stream, target.key.clone());
            }
        } else {
            for (stream, key) in &old {
                if key == &target.key {
                    owners.entry(*stream).or_insert_with(|| key.clone());
                }
            }
            // A failed tick may still have busy streams we cannot see.
            busy = true;
        }
    }
    *relock(&shared.remote_relay.stream_owners) = owners;
    (out, busy)
}

pub(crate) fn stop(
    shared: &Arc<Shared>,
    device: Option<&str>,
    ctx: (bool, bool, &str, u64),
) -> Vec<GatewayOut> {
    let mut out = Vec::new();
    for target in live_targets(shared) {
        let call = make_call(
            empty_caller(),
            ctx,
            None,
            GatewayOp::Stop {
                device: device.map(str::to_owned),
            },
        );
        if let Ok(reply) = call_target(shared, &target, call) {
            out.extend(reply.out);
        }
    }
    out
}

pub(crate) fn peer_gone(shared: &Arc<Shared>, peer: [u8; 16], now_ms: u64) -> Vec<GatewayOut> {
    let ctx = (false, false, "", now_ms);
    let mut out = Vec::new();
    for target in live_targets(shared) {
        let call = make_call(empty_caller(), ctx, None, GatewayOp::PeerGone { peer });
        if let Ok(reply) = call_target(shared, &target, call) {
            out.extend(reply.out);
        }
    }
    out
}

pub(crate) fn all_gone(shared: &Arc<Shared>, now_ms: u64) {
    let ctx = (false, false, "", now_ms);
    for target in live_targets(shared) {
        let call = make_call(empty_caller(), ctx, None, GatewayOp::AllGone);
        let _ = call_target(shared, &target, call);
    }
}
