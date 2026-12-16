//! The phone operations, served through the same paths as the loopback
//! phone page (`remote_reply::api`): allowlist only, a reply is bound to the
//! notice id and state and typed without Enter, dismiss and snooze go
//! through the daemon's own Notice request.
use std::sync::Arc;
use terminator_core::{AgentState, now};
use terminator_relay_proto::app::{NoticeItem, PhoneOp, Response, error_code};

use crate::remote_reply::api::{self, Refusal};
use crate::server::{Shared, relock};

/// Most notices in one message; newest first.
const MAX_ITEMS: usize = 50;
/// Peek text limit, so the answer fits one data frame.
const MAX_SCREEN: usize = 48 * 1024;

/// What the relay client may read and do in the daemon.
pub(super) trait Host {
    fn notices(&self, include_text: bool) -> Vec<NoticeItem>;
    fn peek(&self, notice: &str) -> Result<String, Refusal>;
    /// Types `text` without Enter, only while the notice is still open in
    /// state `seen` and its agent still waits.
    fn reply(&self, notice: &str, seen: AgentState, text: &str) -> Result<(), Refusal>;
    fn notice_action(&self, notice: &str, action: &str) -> Result<(), Refusal>;
}

/// Answers one validated phone operation. `Apns` is the caller's.
pub(super) fn answer(host: &dyn Host, id: u64, op: PhoneOp, include_text: bool) -> Response {
    let done = match op {
        PhoneOp::List => {
            let mut response = Response::ok(id);
            response.items = Some(host.notices(include_text));
            return response;
        }
        PhoneOp::Peek { notice } => match host.peek(&notice) {
            Ok(screen) => {
                let mut response = Response::ok(id);
                response.screen = Some(truncate(screen, MAX_SCREEN));
                return response;
            }
            Err(refusal) => Err(refusal),
        },
        PhoneOp::Reply {
            notice,
            state,
            text,
        } => match parse_state(&state) {
            Some(seen) => host.reply(&notice, seen, &text),
            None => Err(Refusal::Stale),
        },
        PhoneOp::Dismiss { notice } => host.notice_action(&notice, "dismiss"),
        PhoneOp::Snooze { notice, minutes } => {
            let seconds = u64::from(minutes).saturating_mul(60);
            host.notice_action(&notice, &format!("snooze-for:{seconds}"))
        }
        PhoneOp::Apns { .. } => return Response::error(id, error_code::UNSUPPORTED),
    };
    match done {
        Ok(()) => Response::ok(id),
        Err(Refusal::Stale) => Response::error(id, error_code::STALE),
        Err(Refusal::NotFound) => Response::error(id, error_code::NOT_FOUND),
    }
}

fn parse_state(state: &str) -> Option<AgentState> {
    serde_json::from_value(serde_json::Value::String(state.to_owned())).ok()
}

/// The wire name of a state (`waiting_input`).
fn state_name(state: AgentState) -> String {
    serde_json::to_value(state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn truncate(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        text.truncate(end);
    }
    text
}

/// The daemon as the relay client's host.
pub(super) struct SharedHost(pub Arc<Shared>);

impl Host for SharedHost {
    fn notices(&self, include_text: bool) -> Vec<NoticeItem> {
        api::notices(&relock(&self.0.state), include_text, now())
            .into_iter()
            .take(MAX_ITEMS)
            .map(|n| NoticeItem {
                id: n.id,
                agent: n.agent,
                project: n.project,
                state: state_name(n.state),
                created_ms: n.created.saturating_mul(1000),
                text: n.text,
            })
            .collect()
    }

    fn peek(&self, notice: &str) -> Result<String, Refusal> {
        let session = api::peek_session(&relock(&self.0.state), notice)?;
        let runtime = self.0.runtime(&session).map_err(|_| Refusal::NotFound)?;
        let text = relock(&runtime).parser.screen().contents();
        Ok(text)
    }

    fn reply(&self, notice: &str, seen: AgentState, text: &str) -> Result<(), Refusal> {
        let session = api::reply_session(&relock(&self.0.state), notice, seen)?;
        let runtime = self.0.runtime(&session).map_err(|_| Refusal::Stale)?;
        self.0
            .forward_input(&runtime, text.as_bytes())
            .map_err(|_| Refusal::Stale)
    }

    fn notice_action(&self, notice: &str, action: &str) -> Result<(), Refusal> {
        let request = terminator_core::Request::Notice {
            id: notice.to_owned(),
            action: action.to_owned(),
        };
        match self.0.handle(request) {
            Ok(terminator_core::Response::Ok) => Ok(()),
            _ => Err(Refusal::NotFound),
        }
    }
}
