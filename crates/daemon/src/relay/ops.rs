//! The phone operations, served through the same paths as the loopback
//! phone page (`remote_reply::api`): allowlist only, a reply is bound to the
//! notice id and state and typed without Enter, dismiss and snooze go
//! through the daemon's own Notice request. Allow and deny need a fresh
//! device signature (`permission-reply-v2`, see `gate`), never Enter.
use terminator_core::{AgentState, Dismissal};
use terminator_relay_proto::app::{PermissionAuth, PhoneOp, Response, error_code};
use terminator_relay_proto::keys::{self, unb64};
use terminator_relay_proto::permission::{self, DetailsAuth};

pub(super) use super::ops_local::LocalHost;
pub(super) use super::ops_shared::SharedHost;
pub(super) use super::ops_types::{
    Answer, Host, PermissionReply, PromptRefusal, capabilities, with_sessions,
};
use crate::server::{Shared, relock};

/// Most notices in one message; newest first.
pub(crate) const MAX_ITEMS: usize = 50;
/// Peek text limit, so the answer fits one data frame.
pub(crate) const MAX_SCREEN: usize = 48 * 1024;

/// The phone and Noise session that sent one notice operation.
#[derive(Clone, Copy)]
pub(crate) struct Caller<'a> {
    pub(crate) peer: [u8; 16],
    pub(crate) device: &'a str,
    pub(crate) name: &'a str,
    pub(crate) h: &'a [u8],
    pub(crate) room: &'a str,
}

impl Caller<'_> {
    #[cfg(test)]
    pub(crate) fn named(name: &'static str) -> Caller<'static> {
        Caller {
            peer: [0; 16],
            device: "",
            name,
            h: &[],
            room: "",
        }
    }
}

/// Lets tests and internal callers pass either a full [`Caller`] or a
/// legacy `(device, name[, peer])` tuple.
pub(crate) trait IntoCaller<'a> {
    fn into_caller(self) -> Caller<'a>;
}

impl<'a, 'b: 'a> IntoCaller<'a> for &'a Caller<'b> {
    fn into_caller(self) -> Caller<'a> {
        Caller {
            peer: self.peer,
            device: self.device,
            name: self.name,
            h: self.h,
            room: self.room,
        }
    }
}

impl<'a, A: AsRef<str> + ?Sized, B: AsRef<str> + ?Sized> IntoCaller<'a> for (&'a A, &'a B) {
    fn into_caller(self) -> Caller<'a> {
        Caller {
            peer: [0; 16],
            device: self.0.as_ref(),
            name: self.1.as_ref(),
            h: &[],
            room: "",
        }
    }
}

impl<'a, A: AsRef<str> + ?Sized, B: AsRef<str> + ?Sized> IntoCaller<'a>
    for (&'a A, &'a B, [u8; 16])
{
    fn into_caller(self) -> Caller<'a> {
        Caller {
            peer: self.2,
            device: self.0.as_ref(),
            name: self.1.as_ref(),
            h: &[],
            room: "",
        }
    }
}

/// Answers one phone operation with no relay peer (unit tests).
#[cfg(test)]
pub(super) fn answer<'a, C: IntoCaller<'a>>(
    host: &dyn Host,
    pair: (u64, PhoneOp),
    flags: (bool, bool),
    caller: C,
) -> Response {
    answer_from(host, pair, flags, caller)
}

/// Answers one phone operation from `caller`; a queued permission answer
/// returns a deferred marker and sends its final response later.
pub(super) fn answer_from<'a, C: IntoCaller<'a>>(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    caller: C,
) -> Response {
    let caller = caller.into_caller();
    let response = answer_uncapped(host, (id, op.clone()), (include_text, terminal), &caller);
    cap_response(op_kind(&op), response)
}

fn op_kind(op: &PhoneOp) -> Option<super::limits::NoticeOp> {
    super::limits::NoticeOp::of(op)
}

/// Keeps a response inside the operation's encoded byte cap.
fn cap_response(kind: Option<super::limits::NoticeOp>, mut response: Response) -> Response {
    let Some(kind) = kind else {
        return response;
    };
    let max = kind.max_response();
    let encoded = |r: &Response| {
        terminator_relay_proto::app::DaemonMessage::Response(r.clone())
            .encode()
            .map_or(usize::MAX, |b| b.len())
    };
    if let Some(screen) = response.screen.as_mut() {
        let limit = MAX_SCREEN.min(max.saturating_sub(512));
        *screen = truncate(std::mem::take(screen), limit);
    }
    loop {
        if encoded(&response) <= max {
            break;
        }
        let has_items = response
            .items
            .as_ref()
            .is_some_and(|items| !items.is_empty());
        if !has_items {
            break;
        }
        if let Some(items) = response.items.as_mut() {
            items.pop();
        }
    }
    if encoded(&response) > max && response.ok {
        let id = response.id;
        response = Response::error(id, error_code::TOO_LARGE);
    }
    response
}

// sarah-allow(large_function): flat dispatch over every phone operation answer
fn answer_uncapped(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    caller: &Caller<'_>,
) -> Response {
    let done: Result<PermissionReply, PromptRefusal> = match op {
        PhoneOp::List => {
            let mut response = Response::ok(id);
            response.items = Some(with_sessions(
                host.notices(include_text, terminal, Some(caller)),
                terminal,
            ));
            response.capabilities = Some(capabilities(terminal));
            return response;
        }
        PhoneOp::Ping => return Response::ok(id),
        // The screen carries at least the notice text, so the notice-text
        // switch (and `disable_notice_text` policy) gates it too.
        PhoneOp::Peek { .. } if !include_text => {
            return Response::error(id, error_code::UNSUPPORTED);
        }
        PhoneOp::Peek { notice } => match host.peek(&notice, caller) {
            Ok(screen) => {
                let mut response = Response::ok(id);
                response.screen = Some(truncate(screen, MAX_SCREEN));
                return response;
            }
            Err(refusal) => Err(refusal.into()),
        },
        PhoneOp::Reply {
            notice,
            state,
            text,
        } => match parse_state(&state) {
            Some(seen) => host
                .reply(&notice, seen, &text, caller, id)
                .map_err(Into::into),
            None => Err(PromptRefusal::Stale),
        },
        PhoneOp::Dismiss { notice } => host
            .notice_action(&notice, "dismiss", caller)
            .map_err(Into::into)
            .map(|()| PermissionReply::Done),
        PhoneOp::Snooze { notice, minutes } => {
            let seconds = u64::from(minutes).saturating_mul(60);
            host.notice_action(&notice, &format!("snooze-for:{seconds}"), caller)
                .map_err(Into::into)
                .map(|()| PermissionReply::Done)
        }
        PhoneOp::PermissionDetails { notice, event_seq } => {
            match host.permission_details(&notice, event_seq, caller) {
                Ok(details) => {
                    let mut response = Response::ok(id);
                    response.details = Some(Box::new(details));
                    return response;
                }
                Err(refusal) => Err(refusal),
            }
        }
        PhoneOp::Allow {
            notice,
            event_seq,
            auth,
            details,
        } => match shown_hash(&details) {
            Ok(details) => host.permission(
                &Answer {
                    notice: &notice,
                    event_seq,
                    allow: true,
                    auth: &auth,
                    details,
                    device_id: caller.device,
                    device: caller.name,
                    peer: caller.peer,
                    request: id,
                },
                caller,
            ),
            Err(refusal) => Err(refusal),
        },
        PhoneOp::Deny {
            notice,
            event_seq,
            auth,
        } => host.permission(
            &Answer {
                notice: &notice,
                event_seq,
                allow: false,
                auth: &auth,
                details: None,
                device_id: caller.device,
                device: caller.name,
                peer: caller.peer,
                request: id,
            },
            caller,
        ),
        // Apns is the engine's; terminal and chat ops are the hub's.
        _ => return Response::error(id, error_code::UNSUPPORTED),
    };
    match done {
        Ok(PermissionReply::Done) => Response::ok(id),
        Ok(PermissionReply::Deferred) => {
            let mut response = Response::ok(id);
            response.deferred = Some(true);
            response
        }
        Err(PromptRefusal::Stale) => Response::error(id, error_code::STALE),
        Err(PromptRefusal::NotFound) => Response::error(id, error_code::NOT_FOUND),
        Err(PromptRefusal::UnsupportedAgent) => Response::error(id, error_code::UNSUPPORTED_AGENT),
        Err(PromptRefusal::Auth) => Response::error(id, error_code::AUTH),
        Err(PromptRefusal::Truncated) => Response::error(id, error_code::TRUNCATED),
        Err(PromptRefusal::Details) => Response::error(id, error_code::DETAILS),
        Err(PromptRefusal::Unsupported) => Response::error(id, error_code::UNSUPPORTED),
    }
}

/// The hash in an Allow; none for an Allow of the summary.
fn shown_hash(details: &str) -> Result<Option<[u8; 32]>, PromptRefusal> {
    if details.is_empty() {
        return Ok(None);
    }
    permission::decode_hash(details)
        .map(Some)
        .map_err(|_| PromptRefusal::Details)
}

fn parse_state(state: &str) -> Option<AgentState> {
    serde_json::from_value(serde_json::Value::String(state.to_owned())).ok()
}

pub(crate) fn truncate(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        text.truncate(end);
    }
    text
}

/// Marks the notice resolved and records who answered: a deny fires no
/// hook, so nothing else would close it.
pub(crate) fn record_answer(shared: &Shared, notice: &str, allow: bool, device: &str) {
    let mut state = relock(&shared.state);
    let dismiss = state.settings.dismissal == Dismissal::OnResolve;
    if let Some(n) = state.notifications.iter_mut().find(|n| n.id == notice) {
        n.resolved = true;
        n.dismissed |= dismiss;
        let verb = if allow { "Allow once" } else { "Deny" };
        let line = format!("Answered from iPhone {device}: {verb}");
        if !n.details.is_empty() {
            n.details.push('\n');
        }
        n.details.push_str(&line);
    }
    state.revision = state.revision.saturating_add(1);
    drop(state);
    shared
        .persist_pending
        .store(true, std::sync::atomic::Ordering::Release);
}

/// Checks the fresh device signature over (room, h, notice, event, allow),
/// or (room, h, notice, event, details hash) for an Allow of full details,
/// against the active generation's stored device key.
pub(super) fn verify_permission(shared: &Shared, answer: &Answer<'_>, caller: &Caller<'_>) -> bool {
    shared.remote_relay.refresh_store();
    let key = relock(&shared.remote_relay.store)
        .find(caller.device)
        .and_then(|device| unb64(&device.public_key).ok());
    caller.device == answer.device_id
        && key.is_some_and(|key| {
            let (notice, event_seq) = (answer.notice, answer.event_seq);
            let session = (caller.room, caller.h);
            let signed = match answer.details {
                Some(details) => DetailsAuth {
                    notice,
                    event_seq,
                    details,
                }
                .verify(&key, session, answer.auth),
                None => PermissionAuth {
                    notice,
                    event_seq,
                    allow: answer.allow,
                }
                .verify(&key, session, answer.auth),
            };
            signed.is_ok() && keys::device_id(&key).is_ok_and(|id| id == caller.device)
        })
}
