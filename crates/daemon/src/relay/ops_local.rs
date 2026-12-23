//! One generation's own phone host, for notices and sessions it owns.
use std::sync::{Arc, Mutex};
use terminator_core::{AgentState, State, now};
use terminator_relay_proto::app::NoticeItem;
use terminator_relay_proto::permission::Details;

use super::gate::{self, Closed};
use super::ops::{Caller, MAX_ITEMS, verify_permission};
use super::ops_types::{Answer, Host, PermissionReply, PromptRefusal, state_name};
use super::terminal::{Origin, Pending, PermissionJob};
use crate::remote_reply::api::{self, Refusal};
use crate::server::{Runtime, Shared, relock};

/// One generation's own state and sessions, used by its relay bridge.
pub(super) struct LocalHost(pub Arc<Shared>);

impl LocalHost {
    fn last_input(&self, session: &str) -> Option<u64> {
        let runtime = self.0.runtime(session).ok()?;
        let last = relock(&runtime).last_input;
        Some(last)
    }

    /// Later PTY input or an ended session makes a prompt unanswerable for
    /// good: its full details go.
    fn forget_old_details(&self) {
        let sessions = relock(&self.0.remote_relay.gate).detailed_sessions();
        for session in sessions {
            let before = self.last_input(&session).unwrap_or(u64::MAX);
            relock(&self.0.remote_relay.gate).forget_details(&session, before);
        }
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
        self.forget_old_details();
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
                    session: Some(n.session_id),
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
        caller: &Caller<'_>,
        request: u64,
    ) -> Result<PermissionReply, Refusal> {
        let session = api::reply_session(&relock(&self.0.state), notice, seen)?;
        let deferred = caller.peer != [0; 16];
        let mut hub = relock(&self.0.remote_relay.hub);
        hub.enqueue(
            &self.0,
            Pending {
                parts: vec![text.as_bytes().to_vec()],
                device: caller.device.to_owned(),
                session,
                expect: None,
                origin: Origin::Reply {
                    notice: notice.to_owned(),
                    peer: caller.peer,
                    request,
                },
                reserved: false,
                permission: None,
            },
        )
        .map_err(|_| Refusal::Stale)?;
        Ok(if deferred {
            PermissionReply::Deferred
        } else {
            PermissionReply::Done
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

    /// The same rules as the summary in the notice list.
    fn permission_details(
        &self,
        notice: &str,
        event_seq: u64,
        _caller: &Caller<'_>,
    ) -> Result<Details, PromptRefusal> {
        let (session, invocation, agent) = {
            let state = relock(&self.0.state);
            api::permission_session(&state, notice)?;
            prompt_run(&state, notice).ok_or(PromptRefusal::Stale)?
        };
        gate::key_for(&agent, true).ok_or(PromptRefusal::UnsupportedAgent)?;
        let last_input = self.last_input(&session).ok_or(PromptRefusal::Stale)?;
        relock(&self.0.remote_relay.gate)
            .details(notice, (&session, &invocation), (event_seq, last_input))
            .map_err(closed_refusal)
    }

    // sarah-allow(large_function): verifies the answer, reserves the writer and returns one permission reply
    fn permission(
        &self,
        answer: &Answer<'_>,
        caller: &Caller<'_>,
    ) -> Result<PermissionReply, PromptRefusal> {
        let shared = &self.0;
        // Verify the fresh device signature over (room, h, notice, event, allow).
        if !verify_permission(shared, answer, caller) {
            return Err(PromptRefusal::Auth);
        }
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
        let (ticket, previous_input, tick) =
            reserve(shared, &runtime, answer, (&session, &invocation))?;
        let rollback_ticket = ticket.clone();
        let run_last = ticket.last();
        let (done, wait) = if answer.peer == [0; 16] {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            (Some(tx), Some(rx))
        } else {
            (None, None)
        };
        let permission = PermissionJob {
            notice: answer.notice.to_owned(),
            invocation: invocation.clone(),
            allow: answer.allow,
            device_name: answer.device.to_owned(),
            run_last,
            tick,
            previous_input,
            ticket,
            peer: answer.peer,
            request: answer.request,
            done,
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
            rollback_enqueue(
                shared,
                &runtime,
                Rollback {
                    notice: answer.notice,
                    session: &session,
                    invocation: &invocation,
                    ticket: rollback_ticket,
                    tick,
                    previous_input,
                },
            );
            return Err(PromptRefusal::Stale);
        }
        drop(operation);
        if let Some(rx) = wait {
            return match rx.recv() {
                Ok(Ok(())) => Ok(PermissionReply::Done),
                _ => Err(PromptRefusal::Stale),
            };
        }
        Ok(PermissionReply::Deferred)
    }
}

fn closed_refusal(closed: Closed) -> PromptRefusal {
    match closed {
        Closed::Stale => PromptRefusal::Stale,
        Closed::Truncated => PromptRefusal::Truncated,
        Closed::Details => PromptRefusal::Details,
    }
}

fn reserve(
    shared: &Shared,
    runtime: &Arc<Mutex<Runtime>>,
    answer: &Answer<'_>,
    run: (&str, &str),
) -> Result<(gate::Ticket, u64, u64), PromptRefusal> {
    let mut gate = relock(&shared.remote_relay.gate);
    let mut rt = relock(runtime);
    if rt.ended || rt.closing {
        return Err(PromptRefusal::Stale);
    }
    let previous_input = rt.last_input;
    let seen = (answer.event_seq, rt.last_input);
    let ticket = match answer.details {
        Some(shown) if answer.allow => gate.take_details(answer.notice, run, (seen, shown)),
        _ => gate.take(answer.notice, run, (seen.0, seen.1, answer.allow)),
    }
    .map_err(closed_refusal)?;
    let tick = gate.next_tick();
    rt.last_input = tick;
    rt.inputs_in_flight = rt.inputs_in_flight.saturating_add(1);
    Ok((ticket, previous_input, tick))
}

struct Rollback<'a> {
    notice: &'a str,
    session: &'a str,
    invocation: &'a str,
    ticket: gate::Ticket,
    tick: u64,
    previous_input: u64,
}

fn rollback_enqueue(shared: &Shared, runtime: &Arc<Mutex<Runtime>>, rollback: Rollback<'_>) {
    let run = (rollback.session, rollback.invocation);
    let mut gate = relock(&shared.remote_relay.gate);
    gate.rollback(rollback.notice, run, rollback.ticket);
    let mut rt = relock(runtime);
    if rt.last_input == rollback.tick {
        rt.last_input = rollback.previous_input;
    }
    rt.inputs_in_flight = rt.inputs_in_flight.saturating_sub(1);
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
