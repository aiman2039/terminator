//! Notice list aggregation and notice operations across live owners.
use std::sync::Arc;

use terminator_core::Request;
use terminator_core::remote_relay::GatewayCaller;
use terminator_relay_proto::app::{
    NoticeItem, PERMISSION_REPLY_V2, PhoneOp, Response as PhoneResponse, error_code,
};
use terminator_relay_proto::permission;

use super::{Target, base_call, call_target, live_targets, local_target, target_from_paths};
use crate::relay::ops::Caller as OpsCaller;
use crate::remote_reply::api::Refusal;
use crate::server::Shared;

const NOTICE_CAP: usize = 50;

/// The caller context forwarded across generations.
#[derive(Clone, Copy)]
pub(crate) struct NoticeCaller<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub peer: [u8; 16],
    pub request: u64,
    pub h: &'a [u8],
    pub room: &'a str,
}

impl<'a, 'b: 'a> From<&'a OpsCaller<'b>> for NoticeCaller<'a> {
    fn from(caller: &'a OpsCaller<'b>) -> Self {
        Self {
            device: caller.device,
            name: caller.name,
            peer: caller.peer,
            request: 0,
            h: caller.h,
            room: caller.room,
        }
    }
}

pub(crate) fn all_notices(
    shared: &Arc<Shared>,
    include_text: bool,
    terminal: bool,
    caller: Option<&OpsCaller<'_>>,
) -> Vec<NoticeItem> {
    let mut items = Vec::new();
    let room = shared
        .remote_relay
        .identity()
        .map(|identity| identity.room_id.clone())
        .unwrap_or_default();
    let now = crate::relay::now_ms();
    for target in live_targets(shared) {
        let mut call = base_call(terminator_core::remote_relay::GatewayOp::Phone {
            id: 0,
            op: PhoneOp::List,
        });
        call.include_text = include_text;
        call.terminal = terminal;
        call.room.clone_from(&room);
        call.now_ms = now;
        if let Some(caller) = caller {
            call.caller = GatewayCaller {
                peer: caller.peer,
                device: caller.device.to_owned(),
                h: caller.h.to_vec(),
                name: caller.name.to_owned(),
            };
            if !caller.room.is_empty() {
                caller.room.clone_into(&mut call.room);
            }
        }
        let Ok(reply) = call_target(shared, &target, call) else {
            continue;
        };
        super::preserve_out(shared, reply.out);
        let Some(response) = reply.response else {
            continue;
        };
        if !response.ok {
            continue;
        }
        if let Some(list) = response.items {
            items.extend(list);
        }
    }
    items.sort_by_key(|b| std::cmp::Reverse(b.created_ms));
    items.truncate(NOTICE_CAP);
    items
}

fn notice_target(shared: &Arc<Shared>, notice: &str) -> Option<Target> {
    let Some(root) = &shared.catalog_paths else {
        return Some(local_target(shared));
    };
    if !terminator_core::generations::exists(root) {
        return Some(local_target(shared));
    }
    let request = Request::Notice {
        id: notice.to_owned(),
        action: "dismiss".to_owned(),
    };
    let paths = terminator_core::generations::owner_for(root, &request).ok()?;
    target_from_paths(shared, &paths)
}

pub(crate) fn notice_op(
    shared: &Arc<Shared>,
    notice: &str,
    op: PhoneOp,
    caller: Option<NoticeCaller<'_>>,
) -> Result<PhoneResponse, Refusal> {
    // The owner index reads persisted state; a hook notice can be in its
    // owner's memory a moment before it reaches disk. Try every live owner
    // when the index has no match or the matched owner has no such notice.
    let mut targets = Vec::new();
    if let Some(target) = notice_target(shared, notice) {
        targets.push(target);
    }
    for target in live_targets(shared) {
        if !targets.iter().any(|t| t.key == target.key) {
            targets.push(target);
        }
    }
    let room = shared
        .remote_relay
        .identity()
        .map(|identity| identity.room_id.clone())
        .unwrap_or_default();
    let now = crate::relay::now_ms();
    let needs = needed_capability(&op);
    let mut unsupported = false;
    let mut not_found = None;
    for target in targets {
        if needs.is_some_and(|name| !target_proves(shared, &target, (&room, now), name)) {
            unsupported = true;
            continue;
        }
        let mut call = base_call(terminator_core::remote_relay::GatewayOp::Phone {
            id: caller.map_or(0, |c| c.request),
            op: op.clone(),
        });
        call.room.clone_from(&room);
        call.now_ms = now;
        // Only a peek reads notice text. The calling generation checked its
        // own notice-text gate before this; the owner ANDs its local gate.
        call.include_text = matches!(&op, PhoneOp::Peek { .. });
        if let Some(caller) = caller {
            call.caller = GatewayCaller {
                peer: caller.peer,
                device: caller.device.to_owned(),
                h: caller.h.to_vec(),
                name: caller.name.to_owned(),
            };
            if !caller.room.is_empty() {
                caller.room.clone_into(&mut call.room);
            }
        }
        let Ok(reply) = call_target(shared, &target, call) else {
            continue;
        };
        super::preserve_out(shared, reply.out);
        let Some(response) = reply.response else {
            continue;
        };
        if response.ok || response.error.as_deref() != Some(error_code::NOT_FOUND) {
            return Ok(response);
        }
        not_found = Some(response);
    }
    if unsupported {
        return Ok(PhoneResponse::error(
            caller.map_or(0, |c| c.request),
            error_code::UNSUPPORTED,
        ));
    }
    not_found.ok_or(Refusal::NotFound)
}

/// What an owner must advertise before it receives `op`: an older
/// generation ignores `auth`, or the `details` hash of an Allow.
fn needed_capability(op: &PhoneOp) -> Option<&'static str> {
    match op {
        PhoneOp::PermissionDetails { .. } => Some(permission::CAPABILITY),
        PhoneOp::Allow { details, .. } if !details.is_empty() => Some(permission::CAPABILITY),
        PhoneOp::Allow { .. } | PhoneOp::Deny { .. } => Some(PERMISSION_REPLY_V2),
        _ => None,
    }
}

fn target_proves(
    shared: &Arc<Shared>,
    target: &Target,
    (room, now): (&str, u64),
    capability: &str,
) -> bool {
    let mut call = base_call(terminator_core::remote_relay::GatewayOp::Phone {
        id: 0,
        op: PhoneOp::List,
    });
    room.clone_into(&mut call.room);
    call.now_ms = now;
    let Ok(reply) = call_target(shared, target, call) else {
        return false;
    };
    super::preserve_out(shared, reply.out);
    reply.response.is_some_and(|response| {
        response.ok
            && response
                .capabilities
                .as_ref()
                .is_some_and(|caps| caps.iter().any(|c| c == capability))
    })
}
