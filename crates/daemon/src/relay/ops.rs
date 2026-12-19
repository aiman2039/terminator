//! The phone operations, served through the same paths as the loopback
//! phone page (`remote_reply::api`): allowlist only, a reply is bound to the
//! notice id and state and typed without Enter, dismiss and snooze go
//! through the daemon's own Notice request. Allow and deny send one fixed
//! key (`permission-reply-v1`, see `gate`), never Enter.
use std::sync::Arc;
use terminator_core::{AgentState, Dismissal};
use terminator_relay_proto::app::{NoticeItem, PhoneOp, Response, error_code};

pub(super) use super::ops_local::LocalHost;
pub(super) use super::ops_types::{
    Answer, Host, NoticeReply, PermissionReply, PromptRefusal, capabilities, state_name,
    with_sessions,
};
use crate::remote_reply::api::Refusal;
use crate::server::{Shared, relock};

/// Peek text limit, so the answer fits one data frame.
const MAX_SCREEN: usize = 48 * 1024;

/// Answers one phone operation with no relay peer (unit tests).
#[cfg(test)]
pub(super) fn answer(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    (device_id, device): (&str, &str),
) -> Response {
    answer_from(
        host,
        (id, op),
        (include_text, terminal),
        (device_id, device, [0; 16]),
    )
}

/// Answers one phone operation from a relay peer; a queued permission
/// answer returns a deferred marker and sends its final response later.
pub(super) fn answer_from(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    (device_id, device, peer): (&str, &str, [u8; 16]),
) -> Response {
    let allow = matches!(op, PhoneOp::Allow { .. });
    let done: Result<PermissionReply, PromptRefusal> = match op {
        PhoneOp::List => {
            let mut response = Response::ok(id);
            response.items = Some(with_sessions(host.notices(include_text), terminal));
            response.capabilities = Some(capabilities(terminal));
            return response;
        }
        PhoneOp::Ping => return Response::ok(id),
        PhoneOp::Peek { notice } => match host.peek(&notice) {
            Ok(screen) => {
                let mut response = Response::ok(id);
                response.screen = Some(super::gateway::truncate_text(screen, MAX_SCREEN));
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
                .reply(&NoticeReply {
                    device: device_id,
                    notice: &notice,
                    seen,
                    text: &text,
                })
                .map_err(Into::into)
                .map(|()| PermissionReply::Done),
            None => Err(PromptRefusal::Stale),
        },
        PhoneOp::Dismiss { notice } => host
            .notice_action(&notice, "dismiss")
            .map_err(Into::into)
            .map(|()| PermissionReply::Done),
        PhoneOp::Snooze { notice, minutes } => {
            let seconds = u64::from(minutes).saturating_mul(60);
            host.notice_action(&notice, &format!("snooze-for:{seconds}"))
                .map_err(Into::into)
                .map(|()| PermissionReply::Done)
        }
        PhoneOp::Allow { notice, event_seq } | PhoneOp::Deny { notice, event_seq } => host
            .permission(&Answer {
                notice: &notice,
                event_seq,
                allow,
                device_id,
                device,
                peer,
                request: id,
            }),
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
    }
}

fn parse_state(state: &str) -> Option<AgentState> {
    serde_json::from_value(serde_json::Value::String(state.to_owned())).ok()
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

/// The active relay generation as the host: notices and notice operations
/// come from every live owner, and streams route to the session owner.
pub(super) struct SharedHost(pub Arc<Shared>);

fn refusal(response: &Response) -> Result<(), Refusal> {
    if response.ok {
        return Ok(());
    }
    match response.error.as_deref() {
        Some(terminator_relay_proto::app::error_code::NOT_FOUND) => Err(Refusal::NotFound),
        _ => Err(Refusal::Stale),
    }
}

fn prompt_refusal(response: &Response) -> Result<(), PromptRefusal> {
    if response.ok {
        return Ok(());
    }
    match response.error.as_deref() {
        Some(terminator_relay_proto::app::error_code::UNSUPPORTED_AGENT) => {
            Err(PromptRefusal::UnsupportedAgent)
        }
        Some(terminator_relay_proto::app::error_code::NOT_FOUND) => Err(PromptRefusal::NotFound),
        _ => Err(PromptRefusal::Stale),
    }
}

impl Host for SharedHost {
    fn shared(&self) -> &Arc<Shared> {
        &self.0
    }

    fn notices(&self, include_text: bool) -> Vec<NoticeItem> {
        super::gateway::all_notices(&self.0, include_text)
    }

    fn peek(&self, notice: &str) -> Result<String, Refusal> {
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            PhoneOp::Peek {
                notice: notice.to_owned(),
            },
            ("", ""),
        )?;
        if response.ok {
            Ok(response.screen.unwrap_or_default())
        } else {
            Err(Refusal::NotFound)
        }
    }

    fn reply(&self, reply: &NoticeReply<'_>) -> Result<(), Refusal> {
        let response = super::gateway::notice_op(
            &self.0,
            reply.notice,
            PhoneOp::Reply {
                notice: reply.notice.to_owned(),
                state: state_name(reply.seen),
                text: reply.text.to_owned(),
            },
            (reply.device, ""),
        )?;
        refusal(&response)
    }

    fn notice_action(&self, notice: &str, action: &str) -> Result<(), Refusal> {
        let op = if action.starts_with("snooze-for:") {
            let minutes = action
                .strip_prefix("snooze-for:")
                .and_then(|s| s.parse::<u32>().ok())
                .map(|seconds| seconds.saturating_div(60))
                .unwrap_or_default();
            PhoneOp::Snooze {
                notice: notice.to_owned(),
                minutes,
            }
        } else {
            PhoneOp::Dismiss {
                notice: notice.to_owned(),
            }
        };
        let response = super::gateway::notice_op(&self.0, notice, op, ("", ""))?;
        refusal(&response)
    }

    fn permission(&self, answer: &Answer<'_>) -> Result<PermissionReply, PromptRefusal> {
        let op = if answer.allow {
            PhoneOp::Allow {
                notice: answer.notice.to_owned(),
                event_seq: answer.event_seq,
            }
        } else {
            PhoneOp::Deny {
                notice: answer.notice.to_owned(),
                event_seq: answer.event_seq,
            }
        };
        let response = super::gateway::notice_op_from(
            &self.0,
            answer.notice,
            op,
            super::gateway::NoticeCaller {
                device: answer.device_id,
                name: answer.device,
                peer: answer.peer,
                request: answer.request,
            },
        )
        .map_err(|_| PromptRefusal::Stale)?;
        let deferred = response.ok && response.deferred == Some(true);
        prompt_refusal(&response)?;
        Ok(if deferred {
            PermissionReply::Deferred
        } else {
            PermissionReply::Done
        })
    }
}
