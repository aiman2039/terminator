//! Notice list aggregation and notice operations across live owners.
use std::sync::Arc;

use terminator_core::Request;
use terminator_relay_proto::app::{NoticeItem, PhoneOp, Response as PhoneResponse, error_code};

use super::{Target, base_call, call_target, live_targets, local_target, target_from_paths};
use crate::remote_reply::api::Refusal;
use crate::server::Shared;

const NOTICE_CAP: usize = 50;

/// Cuts `text` to at most `max` bytes on a character boundary.
pub(crate) fn truncate_text(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        text.truncate(end);
    }
    text
}

pub(crate) fn all_notices(shared: &Arc<Shared>, include_text: bool) -> Vec<NoticeItem> {
    let mut items = Vec::new();
    for target in live_targets(shared) {
        let mut call = base_call(terminator_core::remote_relay::GatewayOp::Phone {
            id: 0,
            op: PhoneOp::List,
        });
        call.include_text = include_text;
        call.terminal = true;
        let Ok(reply) = call_target(shared, &target, call) else {
            continue;
        };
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

pub(crate) struct NoticeCaller<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub peer: [u8; 16],
    pub request: u64,
}

pub(crate) fn notice_op(
    shared: &Arc<Shared>,
    notice: &str,
    op: PhoneOp,
    (device, name): (&str, &str),
) -> Result<PhoneResponse, Refusal> {
    notice_op_from(
        shared,
        notice,
        op,
        NoticeCaller {
            device,
            name,
            peer: [0; 16],
            request: 0,
        },
    )
}

pub(crate) fn notice_op_from(
    shared: &Arc<Shared>,
    notice: &str,
    op: PhoneOp,
    caller: NoticeCaller<'_>,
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
    let mut not_found = None;
    for target in targets {
        let mut call = base_call(terminator_core::remote_relay::GatewayOp::Phone {
            id: caller.request,
            op: op.clone(),
        });
        caller.device.clone_into(&mut call.caller.device);
        caller.name.clone_into(&mut call.caller.name);
        call.caller.peer = caller.peer;
        let Ok(reply) = call_target(shared, &target, call) else {
            continue;
        };
        let Some(response) = reply.response else {
            continue;
        };
        if response.ok || response.error.as_deref() != Some(error_code::NOT_FOUND) {
            return Ok(response);
        }
        not_found = Some(response);
    }
    not_found.ok_or(Refusal::NotFound)
}
