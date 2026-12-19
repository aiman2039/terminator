//! The phone operations, served through the same paths as the loopback
//! phone page (`remote_reply::api`): allowlist only, a reply is bound to the
//! notice id and state and typed without Enter, dismiss and snooze go
//! through the daemon's own Notice request. Allow and deny send one fixed
//! key (`permission-reply-v1`, see `gate`), never Enter.
use std::sync::Arc;
use terminator_core::{AgentState, Dismissal, State, now};
use terminator_relay_proto::app::{
    NoticeItem, PERMISSION_REPLY_V2, PermissionAuth, PhoneOp, RELAY_PING, Response, error_code,
};
use terminator_relay_proto::keys::{self, unb64};

use super::gate::{self, Closed};
use crate::remote_reply::api::{self, Refusal};
use crate::server::{Shared, relock};

/// Most notices in one message; newest first.
pub(crate) const MAX_ITEMS: usize = 50;
/// Peek text limit, so the answer fits one data frame.
pub(crate) const MAX_SCREEN: usize = 48 * 1024;

/// The phone and Noise session that sent one notice operation.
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

/// Why an allow or deny was refused.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PromptRefusal {
    NotFound,
    /// The prompt may have closed or changed: nothing was typed.
    Stale,
    /// No key map for this agent: nothing was typed.
    UnsupportedAgent,
    /// Missing or bad fresh device signature.
    Auth,
    /// Allow of a truncated summary needs local review; nothing was typed.
    Truncated,
}

impl From<Refusal> for PromptRefusal {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::NotFound => Self::NotFound,
            Refusal::Stale => Self::Stale,
        }
    }
}

/// One answer to a permission prompt.
pub(super) struct Answer<'a> {
    pub notice: &'a str,
    pub event_seq: u64,
    pub allow: bool,
    pub auth: &'a str,
    /// The paired iPhone's name, for the inbox.
    pub device: &'a str,
}

/// What the relay client may read and do in the daemon.
pub(super) trait Host {
    fn notices(
        &self,
        include_text: bool,
        terminal: bool,
        caller: Option<&Caller<'_>>,
    ) -> Vec<NoticeItem>;
    fn peek(&self, notice: &str, caller: &Caller<'_>) -> Result<String, Refusal>;
    /// Types `text` without Enter, only while the notice is still open in
    /// state `seen` and its agent still waits.
    #[expect(
        clippy::too_many_arguments,
        reason = "host reply carries notice, state, text and caller identity"
    )]
    fn reply(
        &self,
        notice: &str,
        seen: AgentState,
        text: &str,
        caller: &Caller<'_>,
    ) -> Result<(), Refusal>;
    fn notice_action(&self, notice: &str, action: &str, caller: &Caller<'_>)
    -> Result<(), Refusal>;
    /// Sends the agent's allow-once or deny key, only while the gate holds.
    fn permission(&self, answer: &Answer<'_>, caller: &Caller<'_>) -> Result<(), PromptRefusal>;
    /// The daemon, for terminal and chat streams (`remote-terminal-v1`).
    fn shared(&self) -> &Arc<Shared>;
}

/// The capabilities the phone sees with the notices; terminal access
/// only while the computer switch is on.
pub(super) fn capabilities(terminal: bool) -> Vec<String> {
    let mut out = vec![PERMISSION_REPLY_V2.to_owned(), RELAY_PING.to_owned()];
    if terminal {
        out.push(terminator_relay_proto::term::CAPABILITY.to_owned());
        out.push(terminator_relay_proto::term::REFLOW_CAPABILITY.to_owned());
        out.push(terminator_relay_proto::review::CAPABILITY.to_owned());
        out.push(terminator_relay_proto::review::AUTH_CAPABILITY.to_owned());
    }
    out
}

/// Answers one validated phone operation from `caller`. `Apns` is the
/// engine's.
pub(super) fn answer(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    caller: &Caller<'_>,
) -> Response {
    let response = answer_uncapped(host, (id, op.clone()), (include_text, terminal), caller);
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

fn answer_uncapped(
    host: &dyn Host,
    (id, op): (u64, PhoneOp),
    (include_text, terminal): (bool, bool),
    caller: &Caller<'_>,
) -> Response {
    let allow = matches!(op, PhoneOp::Allow { .. });
    let done = match op {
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
            Some(seen) => host.reply(&notice, seen, &text, caller).map_err(Into::into),
            None => Err(PromptRefusal::Stale),
        },
        PhoneOp::Dismiss { notice } => host
            .notice_action(&notice, "dismiss", caller)
            .map_err(Into::into),
        PhoneOp::Snooze { notice, minutes } => {
            let seconds = u64::from(minutes).saturating_mul(60);
            host.notice_action(&notice, &format!("snooze-for:{seconds}"), caller)
                .map_err(Into::into)
        }
        PhoneOp::Allow {
            notice,
            event_seq,
            auth,
        }
        | PhoneOp::Deny {
            notice,
            event_seq,
            auth,
        } => host.permission(
            &Answer {
                notice: &notice,
                event_seq,
                allow,
                auth: &auth,
                device: caller.name,
            },
            caller,
        ),
        // Apns is the engine's; terminal and chat ops are the hub's.
        _ => return Response::error(id, error_code::UNSUPPORTED),
    };
    match done {
        Ok(()) => Response::ok(id),
        Err(PromptRefusal::Stale) => Response::error(id, error_code::STALE),
        Err(PromptRefusal::NotFound) => Response::error(id, error_code::NOT_FOUND),
        Err(PromptRefusal::UnsupportedAgent) => Response::error(id, error_code::UNSUPPORTED_AGENT),
        Err(PromptRefusal::Auth) => Response::error(id, error_code::AUTH),
        Err(PromptRefusal::Truncated) => Response::error(id, error_code::TRUNCATED),
    }
}

/// Notice sessions go to the phone only with terminal access on.
pub(super) fn with_sessions(mut items: Vec<NoticeItem>, terminal: bool) -> Vec<NoticeItem> {
    if !terminal {
        for item in &mut items {
            item.session = None;
            item.project_id = None;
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

/// The agent run of a permission notice: `(session, invocation, agent)`.
/// Only the newest open WaitingPermission notice of a run answers for it.
fn prompt_run(state: &State, notice: &str) -> Option<(String, String, String)> {
    let n = state.notifications.iter().find(|n| n.id == notice)?;
    let now = terminator_core::now();
    if n.snoozed_until > now || n.uncertain {
        return None;
    }
    let open = |m: &&terminator_core::Notification| {
        !m.dismissed
            && !m.resolved
            && !m.uncertain
            && m.snoozed_until <= now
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

    /// Marks the notice resolved and records who answered: a deny fires no
    /// hook, so nothing else would close it.
    fn record_answer(&self, answer: &Answer<'_>) {
        let mut state = relock(&self.0.state);
        let dismiss = state.settings.dismissal == Dismissal::OnResolve;
        if let Some(n) = state
            .notifications
            .iter_mut()
            .find(|n| n.id == answer.notice)
        {
            n.resolved = true;
            n.dismissed |= dismiss;
            let verb = if answer.allow { "Allow once" } else { "Deny" };
            let line = format!("Answered from iPhone {}: {verb}", answer.device);
            if !n.details.is_empty() {
                n.details.push('\n');
            }
            n.details.push_str(&line);
        }
        state.revision = state.revision.saturating_add(1);
        drop(state);
        self.0
            .persist_pending
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

impl Host for LocalHost {
    fn shared(&self) -> &Arc<Shared> {
        &self.0
    }

    fn notices(
        &self,
        include_text: bool,
        _terminal: bool,
        _caller: Option<&Caller<'_>>,
    ) -> Vec<NoticeItem> {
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
                    project_id: Some(n.project_id),
                    state: state_name(n.state),
                    created_ms: n.created.saturating_mul(1000),
                    text: n.text,
                    permission,
                    session: Some(n.session),
                }
            })
            .collect()
    }

    fn peek(&self, notice: &str, _caller: &Caller<'_>) -> Result<String, Refusal> {
        let session = api::peek_session(&relock(&self.0.state), notice)?;
        let runtime = self.0.runtime(&session).map_err(|_| Refusal::NotFound)?;
        let text = relock(&runtime).parser.screen().contents();
        Ok(text)
    }

    fn reply(
        &self,
        notice: &str,
        seen: AgentState,
        text: &str,
        _caller: &Caller<'_>,
    ) -> Result<(), Refusal> {
        self.0
            .reply_to_notice(notice, seen, text)
            .map_err(|error| match error {
                crate::server::NoticeReplyError::NotFound => Refusal::NotFound,
                crate::server::NoticeReplyError::Stale | crate::server::NoticeReplyError::Input => {
                    Refusal::Stale
                }
            })
    }

    fn notice_action(
        &self,
        notice: &str,
        action: &str,
        _caller: &Caller<'_>,
    ) -> Result<(), Refusal> {
        let request = terminator_core::Request::Notice {
            id: notice.to_owned(),
            action: action.to_owned(),
        };
        match self.0.handle(request) {
            Ok(terminator_core::Response::Ok) => Ok(()),
            _ => Err(Refusal::NotFound),
        }
    }

    fn permission(&self, answer: &Answer<'_>, caller: &Caller<'_>) -> Result<(), PromptRefusal> {
        let shared = &self.0;
        // Verify the fresh device signature over (room, h, notice, event, allow).
        let key = relock(&shared.remote_relay.store)
            .find(caller.device)
            .and_then(|device| unb64(&device.public_key).ok());
        let signed = key.is_some_and(|key| {
            let auth = PermissionAuth {
                notice: answer.notice,
                event_seq: answer.event_seq,
                allow: answer.allow,
            };
            auth.verify(&key, (caller.room, caller.h), answer.auth)
                .is_ok()
                && keys::device_id(&key).is_ok_and(|id| id == caller.device)
        });
        if !signed {
            return Err(PromptRefusal::Auth);
        }
        // Hook events and client input take this lock too: nothing can
        // come between the checks and the reservation below.
        let operation = relock(&shared.terminal_operations);
        let (session, invocation, agent) = {
            let state = relock(&shared.state);
            api::reply_session(&state, answer.notice, AgentState::WaitingPermission)?;
            prompt_run(&state, answer.notice).ok_or(PromptRefusal::Stale)?
        };
        let key = gate::key_for(&agent, answer.allow).ok_or(PromptRefusal::UnsupportedAgent)?;
        let runtime = shared.runtime(&session).map_err(|_| PromptRefusal::Stale)?;
        let writer = {
            let mut gate = relock(&shared.remote_relay.gate);
            let mut rt = relock(&runtime);
            if rt.ended || rt.closing {
                return Err(PromptRefusal::Stale);
            }
            let run = (session.as_str(), invocation.as_str());
            gate.take(
                answer.notice,
                run,
                (answer.event_seq, rt.last_input, answer.allow),
            )
            .map_err(|closed| match closed {
                Closed::Stale => PromptRefusal::Stale,
                Closed::Truncated => PromptRefusal::Truncated,
            })?;
            rt.last_input = gate.next_tick();
            rt.inputs_in_flight = rt.inputs_in_flight.saturating_add(1);
            Arc::clone(&rt.writer)
        };
        drop(operation);
        shared
            .write_reserved(&runtime, &writer, key)
            .map_err(|_| PromptRefusal::Stale)?;
        self.record_answer(answer);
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
        Some(terminator_relay_proto::app::error_code::AUTH) => Err(PromptRefusal::Auth),
        Some(terminator_relay_proto::app::error_code::TRUNCATED) => Err(PromptRefusal::Truncated),
        _ => Err(PromptRefusal::Stale),
    }
}

impl Host for SharedHost {
    fn shared(&self) -> &Arc<Shared> {
        &self.0
    }

    fn notices(
        &self,
        include_text: bool,
        terminal: bool,
        caller: Option<&Caller<'_>>,
    ) -> Vec<NoticeItem> {
        super::gateway::all_notices(&self.0, include_text, terminal, caller)
    }

    fn peek(&self, notice: &str, caller: &Caller<'_>) -> Result<String, Refusal> {
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            PhoneOp::Peek {
                notice: notice.to_owned(),
            },
            Some(super::gateway::NoticeCaller::from(caller)),
        )?;
        if response.ok {
            Ok(response.screen.unwrap_or_default())
        } else {
            Err(Refusal::NotFound)
        }
    }

    fn reply(
        &self,
        notice: &str,
        seen: AgentState,
        text: &str,
        caller: &Caller<'_>,
    ) -> Result<(), Refusal> {
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            PhoneOp::Reply {
                notice: notice.to_owned(),
                state: state_name(seen),
                text: text.to_owned(),
            },
            Some(super::gateway::NoticeCaller::from(caller)),
        )?;
        refusal(&response)
    }

    fn notice_action(
        &self,
        notice: &str,
        action: &str,
        caller: &Caller<'_>,
    ) -> Result<(), Refusal> {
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
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            op,
            Some(super::gateway::NoticeCaller::from(caller)),
        )?;
        refusal(&response)
    }

    fn permission(&self, answer: &Answer<'_>, caller: &Caller<'_>) -> Result<(), PromptRefusal> {
        let op = if answer.allow {
            PhoneOp::Allow {
                notice: answer.notice.to_owned(),
                event_seq: answer.event_seq,
                auth: answer.auth.to_owned(),
            }
        } else {
            PhoneOp::Deny {
                notice: answer.notice.to_owned(),
                event_seq: answer.event_seq,
                auth: answer.auth.to_owned(),
            }
        };
        let mut forwarded = super::gateway::NoticeCaller::from(caller);
        forwarded.name = answer.device;
        let response = super::gateway::notice_op(&self.0, answer.notice, op, Some(forwarded))
            .map_err(|_| PromptRefusal::Stale)?;
        prompt_refusal(&response)
    }
}
