//! The phone operations, served through the same paths as the loopback
//! phone page (`remote_reply::api`): allowlist only, a reply is bound to the
//! notice id and state and typed without Enter, dismiss and snooze go
//! through the daemon's own Notice request. Allow and deny send one fixed
//! key (`permission-reply-v1`, see `gate`), never Enter.
use std::sync::Arc;
use terminator_core::{AgentState, Dismissal, State, now};
use terminator_relay_proto::app::{NoticeItem, PERMISSION_REPLY, PhoneOp, Response, error_code};

use super::gate::{self, Closed};
use super::terminal::{Origin, Pending, PermissionJob};
use crate::remote_reply::api::{self, Refusal};
use crate::server::{Shared, relock};

/// Most notices in one message; newest first.
const MAX_ITEMS: usize = 50;
/// Peek text limit, so the answer fits one data frame.
const MAX_SCREEN: usize = 48 * 1024;

/// Why an allow or deny was refused.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PromptRefusal {
    NotFound,
    /// The prompt may have closed or changed: nothing was typed.
    Stale,
    /// No key map for this agent: nothing was typed.
    UnsupportedAgent,
}

impl From<Refusal> for PromptRefusal {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::NotFound => Self::NotFound,
            Refusal::Stale => Self::Stale,
        }
    }
}

/// One free text reply to a notice.
pub(super) struct NoticeReply<'a> {
    pub device: &'a str,
    pub notice: &'a str,
    pub seen: AgentState,
    pub text: &'a str,
}

/// One answer to a permission prompt.
pub(super) struct Answer<'a> {
    pub notice: &'a str,
    pub event_seq: u64,
    pub allow: bool,
    /// The paired device id, for revoke cancellation.
    pub device_id: &'a str,
    /// The paired iPhone's name, for the inbox.
    pub device: &'a str,
}

/// What the relay client may read and do in the daemon.
pub(super) trait Host {
    fn notices(&self, include_text: bool) -> Vec<NoticeItem>;
    fn peek(&self, notice: &str) -> Result<String, Refusal>;
    /// Types `text` without Enter, only while the notice still waits for
    /// input and its agent still waits.
    fn reply(&self, reply: &NoticeReply<'_>) -> Result<(), Refusal>;
    fn notice_action(&self, notice: &str, action: &str) -> Result<(), Refusal>;
    /// Sends the agent's allow-once or deny key, only while the gate holds.
    fn permission(&self, answer: &Answer<'_>) -> Result<(), PromptRefusal>;
    /// The daemon, for terminal and chat streams (`remote-terminal-v1`).
    fn shared(&self) -> &Arc<Shared>;
}

/// The capabilities the phone sees with the notices; terminal access
/// only while the computer switch is on.
pub(super) fn capabilities(terminal: bool) -> Vec<String> {
    let mut out = vec![PERMISSION_REPLY.to_owned()];
    if terminal {
        out.push(terminator_relay_proto::term::CAPABILITY.to_owned());
        out.push(terminator_relay_proto::term::REFLOW_CAPABILITY.to_owned());
    }
    out
}

/// Answers one validated phone operation from `device` (its id and its
/// name). `Apns` is the caller's.
pub(super) fn answer(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    (device_id, device): (&str, &str),
) -> Response {
    let allow = matches!(op, PhoneOp::Allow { .. });
    let done = match op {
        PhoneOp::List => {
            let mut response = Response::ok(id);
            response.items = Some(with_sessions(host.notices(include_text), terminal));
            response.capabilities = Some(capabilities(terminal));
            return response;
        }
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
                .map_err(Into::into),
            None => Err(PromptRefusal::Stale),
        },
        PhoneOp::Dismiss { notice } => host.notice_action(&notice, "dismiss").map_err(Into::into),
        PhoneOp::Snooze { notice, minutes } => {
            let seconds = u64::from(minutes).saturating_mul(60);
            host.notice_action(&notice, &format!("snooze-for:{seconds}"))
                .map_err(Into::into)
        }
        PhoneOp::Allow { notice, event_seq } | PhoneOp::Deny { notice, event_seq } => host
            .permission(&Answer {
                notice: &notice,
                event_seq,
                allow,
                device_id,
                device,
            }),
        // Apns is the engine's; terminal and chat ops are the hub's.
        _ => return Response::error(id, error_code::UNSUPPORTED),
    };
    match done {
        Ok(()) => Response::ok(id),
        Err(PromptRefusal::Stale) => Response::error(id, error_code::STALE),
        Err(PromptRefusal::NotFound) => Response::error(id, error_code::NOT_FOUND),
        Err(PromptRefusal::UnsupportedAgent) => Response::error(id, error_code::UNSUPPORTED_AGENT),
    }
}

/// Notice sessions go to the phone only with terminal access on.
pub(super) fn with_sessions(mut items: Vec<NoticeItem>, terminal: bool) -> Vec<NoticeItem> {
    if !terminal {
        for item in &mut items {
            item.session = None;
        }
    }
    items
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

/// The agent run of a permission notice: `(session, invocation, agent)`.
/// Only the newest open WaitingPermission notice of a run answers for it.
fn prompt_run(state: &State, notice: &str) -> Option<(String, String, String)> {
    let n = state.notifications.iter().find(|n| n.id == notice)?;
    let open = |m: &&terminator_core::Notification| {
        !m.dismissed
            && !m.resolved
            && m.state == AgentState::WaitingPermission
            && m.session_id == n.session_id
            && m.invocation_id == n.invocation_id
    };
    let newest = state
        .notifications
        .iter()
        .filter(open)
        .max_by_key(|m| m.created)?;
    if newest.id != n.id {
        return None;
    }
    let agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == n.invocation_id && a.session_id == n.session_id)?;
    Some((
        n.session_id.clone(),
        n.invocation_id.clone(),
        agent.kind.clone(),
    ))
}

/// One generation's own state and sessions, used by its relay bridge.
pub(super) struct LocalHost(pub Arc<Shared>);

impl LocalHost {
    fn last_input(&self, session: &str) -> Option<u64> {
        let runtime = self.0.runtime(session).ok()?;
        let last = relock(&runtime).last_input;
        Some(last)
    }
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

impl Host for LocalHost {
    fn shared(&self) -> &Arc<Shared> {
        &self.0
    }

    fn notices(&self, include_text: bool) -> Vec<NoticeItem> {
        let (views, runs) = {
            let state = relock(&self.0.state);
            let views: Vec<_> = api::notices(&state, include_text, now())
                .into_iter()
                .take(MAX_ITEMS)
                .collect();
            let runs: Vec<_> = views
                .iter()
                .map(|v| {
                    (v.state == AgentState::WaitingPermission)
                        .then(|| prompt_run(&state, &v.id))
                        .flatten()
                        .filter(|(_, _, agent)| gate::key_for(agent, true).is_some())
                })
                .collect();
            (views, runs)
        };
        views
            .into_iter()
            .zip(runs)
            .map(|(n, run)| {
                let permission = run.and_then(|(session, invocation, _)| {
                    let last = self.last_input(&session)?;
                    relock(&self.0.remote_relay.gate).permission(
                        &n.id,
                        (&session, &invocation),
                        last,
                    )
                });
                NoticeItem {
                    id: n.id,
                    agent: n.agent,
                    project: n.project,
                    state: state_name(n.state),
                    created_ms: n.created.saturating_mul(1000),
                    text: n.text,
                    permission,
                    session: Some(n.session),
                }
            })
            .collect()
    }

    fn peek(&self, notice: &str) -> Result<String, Refusal> {
        let session = api::peek_session(&relock(&self.0.state), notice)?;
        let runtime = self.0.runtime(&session).map_err(|_| Refusal::NotFound)?;
        let text = relock(&runtime).parser.screen().contents();
        Ok(text)
    }

    fn reply(&self, reply: &NoticeReply<'_>) -> Result<(), Refusal> {
        let session = api::reply_session(&relock(&self.0.state), reply.notice, reply.seen)?;
        let mut hub = relock(&self.0.remote_relay.hub);
        hub.enqueue(
            &self.0,
            Pending {
                parts: vec![reply.text.as_bytes().to_vec()],
                device: reply.device.to_owned(),
                session,
                expect: None,
                origin: Origin::Reply {
                    notice: reply.notice.to_owned(),
                },
                reserved: false,
                permission: None,
            },
        )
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

    fn permission(&self, answer: &Answer<'_>) -> Result<(), PromptRefusal> {
        let shared = &self.0;
        // Hook events and client input take this lock too: nothing can
        // come between the checks and the reservation below.
        let operation = relock(&shared.terminal_operations);
        let (session, invocation, agent) = {
            let state = relock(&shared.state);
            api::permission_session(&state, answer.notice)?;
            prompt_run(&state, answer.notice).ok_or(PromptRefusal::Stale)?
        };
        let key = gate::key_for(&agent, answer.allow).ok_or(PromptRefusal::UnsupportedAgent)?;
        let runtime = shared.runtime(&session).map_err(|_| PromptRefusal::Stale)?;
        let (ticket, previous_input, tick) = {
            let mut gate = relock(&shared.remote_relay.gate);
            let mut rt = relock(&runtime);
            if rt.ended || rt.closing {
                return Err(PromptRefusal::Stale);
            }
            let run = (session.as_str(), invocation.as_str());
            let previous_input = rt.last_input;
            let ticket = gate
                .take(answer.notice, run, (answer.event_seq, rt.last_input))
                .map_err(|Closed::Stale| PromptRefusal::Stale)?;
            let tick = gate.next_tick();
            rt.last_input = tick;
            rt.inputs_in_flight = rt.inputs_in_flight.saturating_add(1);
            (ticket, previous_input, tick)
        };
        let rollback_ticket = ticket.clone();
        let run_last = ticket.last();
        let permission = PermissionJob {
            notice: answer.notice.to_owned(),
            invocation: invocation.clone(),
            allow: answer.allow,
            device_name: answer.device.to_owned(),
            run_last,
            tick,
            previous_input,
            ticket,
        };
        let queued = {
            let mut hub = relock(&shared.remote_relay.hub);
            hub.enqueue(
                shared,
                Pending {
                    parts: vec![key.to_vec()],
                    device: answer.device_id.to_owned(),
                    session: session.clone(),
                    expect: Some(AgentState::WaitingPermission),
                    origin: Origin::Permission,
                    reserved: true,
                    permission: Some(permission),
                },
            )
        };
        if queued.is_err() {
            let mut gate = relock(&shared.remote_relay.gate);
            gate.rollback(answer.notice, (&session, &invocation), rollback_ticket);
            let mut rt = relock(&runtime);
            if rt.last_input == tick {
                rt.last_input = previous_input;
            }
            rt.inputs_in_flight = rt.inputs_in_flight.saturating_sub(1);
            return Err(PromptRefusal::Stale);
        }
        drop(operation);
        Ok(())
    }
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

    fn permission(&self, answer: &Answer<'_>) -> Result<(), PromptRefusal> {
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
        let response = super::gateway::notice_op(
            &self.0,
            answer.notice,
            op,
            (answer.device_id, answer.device),
        )
        .map_err(|_| PromptRefusal::Stale)?;
        prompt_refusal(&response)
    }
}
