// sarah-allow-file(large_file): hook batch apply and quota notices are one request handler
use anyhow::{Context, Result};
use std::{collections::HashSet, time::Duration};
use terminator_core::*;

use super::super::super::shared::{Shared, relock};
use super::Outcome;
use crate::ntfy;

struct PendingHook {
    session: String,
    invocation: String,
    kind: String,
    state: AgentState,
    request_id: Option<String>,
    parent_invocation_id: Option<String>,
    prompt: Option<terminator_core::remote_relay::PromptSignal>,
    fresh: bool,
    created: bool,
    nid: Option<String>,
    ping: Option<ntfy::Ping>,
    ping_configured: bool,
    ntfy_key: String,
    should_os: bool,
}

impl Shared {
    pub(super) fn on_notice(&self, id: &str, action: &str) -> Result<Outcome> {
        let mut s = relock(&self.state);
        let n = s
            .notifications
            .iter_mut()
            .find(|n| n.id == id)
            .context("Unknown notification")?;
        agent_workflow::apply(n, action, now())?;
        s.revision = s.revision.saturating_add(1);
        Ok(Outcome::Changed)
    }

    pub(super) fn on_terminal_notify(
        &self,
        session: &str,
        title: &str,
        body: &str,
    ) -> Result<Outcome> {
        let mut state = relock(&self.state);
        let os = state.settings.terminal_notifications_os;
        let id = state.terminal_notice(session, title, body)?;
        drop(state);
        if os && let Some(id) = id {
            let _ = self.alerts.try_send(crate::workers::Alert::Notice(id));
        }
        Ok(Outcome::Changed)
    }

    /// An agent quota alert on the channels the GUI opted into. Display
    /// only: never an agent lifecycle event and never input to an agent.
    /// `[inbox, os, ntfy]` are the GUI's opt-in channels.
    pub(super) fn on_quota_notify(
        &self,
        session: &str,
        title: &str,
        [inbox, os, ntfy]: [bool; 3],
    ) -> Result<Outcome> {
        let title: String = title
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
        let mut state = relock(&self.state);
        let id = if inbox {
            state.quota_notice(session, &title)?
        } else {
            None
        };
        let ping = ntfy
            .then(|| ntfy::Ping::quota(&state.settings, &title))
            .flatten();
        drop(state);
        if os {
            let summary = title.clone();
            let notice = id.clone().unwrap_or_default();
            let _ = self
                .alerts
                .try_send(crate::workers::Alert::Quota { summary, notice });
        }
        if let Some(ping) = ping
            && relock(&self.ntfy_cooldown).allow(&format!("quota:{title}"), now())
        {
            let _ = self.ntfy.try_send(ntfy::Job::Ping(ping));
        }
        Ok(if id.is_some() {
            Outcome::Changed
        } else {
            Outcome::Reply(Response::Ok)
        })
    }

    pub(super) fn on_dismiss_terminal_notice(&self, id: &str) -> Result<Outcome> {
        let mut state = relock(&self.state);
        let notice = state
            .terminal_notices
            .iter_mut()
            .find(|n| n.id == id)
            .context("Unknown terminal notice")?;
        notice.dismissed = true;
        state.revision = state.revision.saturating_add(1);
        Ok(Outcome::Changed)
    }

    /// A new hook event: spooled ones go first, in order, and the live event
    /// joins the same batch so a spooled request closed by the live event
    /// publishes no alert.
    pub(super) fn on_new_hook(&self, event: HookEvent) -> Result<Outcome> {
        let _operation = relock(&self.terminal_operations);
        let mut events = self.collect_spool_replay();
        events.push((event, true));
        self.apply_hook_batch(events, true)?;
        Ok(Outcome::Deferred)
    }

    /// Applies hook events the helper spooled while no daemon answered
    /// (`agent_workflow::spool`). An event for a session this daemon does
    /// not own stays for its owner. Events are compared with the agent state
    /// accepted before replay, so all queued events for a run apply in order
    /// even when they share a second. A spooled event older than 60 s or with
    /// uncertain order before replay never opens a phone prompt.
    pub(crate) fn drain_hook_spool(&self) {
        let _operation = relock(&self.terminal_operations);
        self.drain_hook_spool_locked();
    }

    fn drain_hook_spool_locked(&self) {
        let replay = self.collect_spool_replay();
        if replay.is_empty() {
            return;
        }
        if self.apply_hook_batch(replay, false).unwrap_or(false) {
            self.persist_pending
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }

    fn collect_spool_replay(&self) -> Vec<(HookEvent, bool)> {
        use agent_workflow::spool;
        let data = self
            .catalog_paths
            .as_ref()
            .unwrap_or(&self.paths)
            .data
            .clone();
        if !spool::pending(&data) {
            return Vec::new();
        }
        let now = now();
        // Snapshot only states accepted before replay. Later queued events
        // for the same run must not look older because an earlier replayed
        // event updated the record.
        let before: Vec<(String, String, u64, Option<u64>)> = {
            let state = relock(&self.state);
            state
                .agents
                .iter()
                .map(|a| {
                    (
                        a.session_id.clone(),
                        a.invocation_id.clone(),
                        a.updated,
                        a.sequence,
                    )
                })
                .collect()
        };
        let mut replay = Vec::new();
        let _ = spool::drain(&data, now, |entry| {
            let e = &entry.event;
            let invocation = e.effective_invocation_id();
            let owned = relock(&self.state)
                .sessions
                .iter()
                .any(|s| s.id == e.terminal_session_id && s.lifecycle.live());
            // The same proof as a live hook connection: the terminal's token.
            let token = constant_time_eq(&entry.token, &self.auth)
                || self.runtime(&e.terminal_session_id).is_ok_and(|r| {
                    let r = relock(&r);
                    !r.token.is_empty() && constant_time_eq(&r.token, &entry.token)
                });
            if !owned {
                return false;
            }
            if !token {
                return true;
            }
            let prior = before.iter().find(|(session, old_invocation, _, _)| {
                *session == e.terminal_session_id && *old_invocation == invocation
            });
            let (order_known, old) = match prior {
                None => (true, false),
                Some((_, _, updated, sequence)) => match (*updated).cmp(&entry.at) {
                    std::cmp::Ordering::Greater => (true, true),
                    std::cmp::Ordering::Equal => match (sequence, e.sequence) {
                        (Some(old), Some(new)) => (true, new <= *old),
                        _ => (false, false),
                    },
                    std::cmp::Ordering::Less => (true, false),
                },
            };
            if old {
                return true;
            }
            replay.push((e.clone(), entry.fresh(now) && order_known));
            true
        });
        replay
    }

    /// Applies all events first, then updates turns, the phone gate, and
    /// publishes alerts or pushes only for notices still pending at the end.
    // sarah-allow(large_function, deep_function): applies one ordered hook batch under one lock
    fn apply_hook_batch(&self, events: Vec<(HookEvent, bool)>, strict_last: bool) -> Result<bool> {
        if events.is_empty() {
            return Ok(false);
        }
        // Lock every session of this batch in a stable order, then the gate:
        // hook events and permission key writes of one session never interleave.
        let mut sessions: Vec<String> = events
            .iter()
            .map(|(event, _)| event.terminal_session_id.clone())
            .collect();
        sessions.sort_unstable();
        sessions.dedup();
        let session_locks: Vec<_> = sessions
            .iter()
            .map(|session| self.remote_relay.session_lock(session))
            .collect();
        let _session_guards: Vec<_> = session_locks.iter().map(|lock| relock(lock)).collect();
        let mut gate = relock(&self.remote_relay.gate);
        let mut labelled = HashSet::new();
        for (event, _) in &events {
            if event.state == AgentState::Running
                && event.parent_invocation_id.is_none()
                && labelled.insert((
                    event.terminal_session_id.clone(),
                    event.agent_invocation_id.clone(),
                ))
            {
                self.label_agent_run(event);
            }
        }
        let last = events.len().saturating_sub(1);
        let mut pending = Vec::new();
        let mut pushes = Vec::new();
        let mut any_applied = false;
        let mut deferred_error = None;
        {
            let mut state = relock(&self.state);
            let relay_enabled = state.settings.remote_relay.enabled;
            for (index, (mut event, fresh)) in events.into_iter().enumerate() {
                // Full details go to the memory of the gate only, and only
                // while an iPhone can ask for them.
                let mut prompt = event.prompt.clone();
                if let Some(signal) = &mut event.prompt {
                    signal.drop_details();
                }
                if !relay_enabled && let Some(signal) = &mut prompt {
                    signal.drop_details();
                }
                let should_os = state.settings.os_events.contains(&event.state);
                let ping = ntfy::Ping::from_event(&state.settings, &event);
                let invocation = event.effective_invocation_id();
                let key = format!("{invocation}:{}", event.state as u8);
                let session = event.terminal_session_id.clone();
                let kind = event.agent_kind.clone();
                let agent_state = event.state;
                let request_id = event.request_id.clone();
                let parent_invocation_id = event.parent_invocation_id.clone();
                let revision = state.revision;
                let nid = match state.apply_hook(event) {
                    Ok(nid) => nid,
                    Err(error) if strict_last && index == last => {
                        deferred_error = Some(error);
                        break;
                    }
                    Err(_) => continue,
                };
                if state.revision == revision {
                    continue;
                }
                any_applied = true;
                pending.push(PendingHook {
                    session,
                    invocation,
                    kind,
                    state: agent_state,
                    request_id,
                    parent_invocation_id,
                    prompt,
                    fresh,
                    created: nid.is_some(),
                    nid,
                    ping_configured: ping.is_some(),
                    ping,
                    ntfy_key: key,
                    should_os,
                });
            }
            // Apply all changes before publishing: a notice closed later in
            // this batch raises no alert or push.
            for item in &mut pending {
                let keep = item.nid.as_ref().is_some_and(|id| {
                    state
                        .notifications
                        .iter()
                        .any(|n| &n.id == id && !n.resolved && !n.dismissed)
                });
                if !keep {
                    item.nid = None;
                    item.ping = None;
                    item.should_os = false;
                } else if let Some(nid) = item.nid.as_deref()
                    && let Some(push) = push_notice_item(&state, nid)
                {
                    pushes.push(push);
                }
            }
        }
        let owner = self.relay_owner.load(std::sync::atomic::Ordering::Acquire);
        let relay_enabled = owner && relock(&self.state).settings.remote_relay.enabled;
        for push in pushes {
            if owner {
                if relay_enabled {
                    self.remote_relay.queue_push_notice(push);
                }
            } else {
                // A draining generation has no relay socket: offer the notice
                // to the active owner so it pushes before desktop focus can
                // dismiss the notice.
                crate::relay::gateway::forward_push_notice(self, push);
            }
        }
        for item in &pending {
            if item.parent_invocation_id.is_none() {
                self.mark_turn(&item.session, (&item.invocation, &item.kind), item.state);
            }
            gate.on_hook(&crate::relay::gate::HookMark {
                session: &item.session,
                invocation: &item.invocation,
                state: item.state,
                request_id: item.request_id.as_deref(),
                root: item.parent_invocation_id.is_none(),
                signal: item.prompt.as_ref(),
                fresh: item.fresh,
            });
        }
        drop(gate);
        let mut traces = Vec::new();
        for item in &mut pending {
            let inbox: &str = if item.created && item.nid.is_none() {
                "suppressed (closed before publish)"
            } else if item.created {
                "sent"
            } else {
                "suppressed (no new notice or disabled)"
            };
            let (os_send, mut os_reason): (bool, &str) = if item.created && item.nid.is_none() {
                (false, "suppressed (closed before publish)")
            } else if item.nid.is_some() && !item.should_os {
                (false, "suppressed (OS event off)")
            } else if item.nid.is_some() {
                self.os_alert_decision(&item.session)
            } else {
                (false, "suppressed (no new notice)")
            };
            let mut ntfy_reason: &str = if !item.created {
                "suppressed (no new notice)"
            } else if item.nid.is_none() {
                "suppressed (closed before publish)"
            } else if !item.ping_configured {
                "suppressed (off or invalid settings)"
            } else {
                "suppressed"
            };
            if let Some(nid) = item.nid.take() {
                let urgent = matches!(
                    item.state,
                    AgentState::WaitingPermission | AgentState::WaitingInput
                );
                if let Some(ping) = item.ping.take() {
                    if urgent {
                        // Urgent permissions and questions have their own
                        // budget; a completion push never consumes it.
                        if self.ntfy.try_send(ntfy::Job::Urgent).is_ok() {
                            ntfy_reason = "queued urgent (own budget; rechecked before send)";
                        } else {
                            ntfy_reason = "suppressed (worker busy)";
                        }
                    } else if relock(&self.ntfy_cooldown).allow(&item.ntfy_key, now()) {
                        if self.ntfy.try_send(ntfy::Job::Ping(ping)).is_ok() {
                            ntfy_reason = "sent";
                        } else {
                            ntfy_reason = "suppressed (worker busy)";
                        }
                    } else {
                        ntfy_reason = "suppressed (rate limit)";
                    }
                }
                if os_send
                    && self
                        .alerts
                        .try_send(crate::workers::Alert::Notice(nid))
                        .is_err()
                {
                    os_reason = "suppressed (alert worker busy)";
                }
            }
            if item.state.actionable() {
                traces.push((
                    item.session.clone(),
                    item.state,
                    inbox,
                    os_reason,
                    ntfy_reason,
                ));
            }
        }
        if !traces.is_empty() {
            let created_at = now();
            let mut state = relock(&self.state);
            for (session, state_label, inbox, os, ntfy_reason) in traces {
                let list = state.alert_traces.entry(session).or_default();
                list.push(terminator_core::AlertTrace {
                    created: created_at,
                    state: state_label,
                    inbox: inbox.to_owned(),
                    os: os.to_owned(),
                    ntfy: ntfy_reason.to_owned(),
                });
                if list.len() > 8 {
                    list.remove(0);
                }
            }
            state.revision = state.revision.saturating_add(1);
        }
        if any_applied {
            self.persist_pending
                .store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some(error) = deferred_error {
            return Err(error.into());
        }
        Ok(any_applied)
    }

    /// Usage only (`agent-usage-statusline-v1`): no turn, notice, alert or
    /// ntfy push, and no lifecycle change.
    pub(super) fn on_hook_usage(&self, event: &HookEvent) -> Result<Outcome> {
        let changed = relock(&self.state).apply_hook_usage(event)?;
        Ok(if changed {
            Outcome::Deferred
        } else {
            Outcome::Reply(Response::Ok)
        })
    }

    /// Queues the token for the ntfy worker, which writes the OS credential
    /// store; this request never waits for it.
    pub(super) fn on_ntfy_token(&self, token: String) -> Result<Outcome> {
        let token = zeroize::Zeroizing::new(token);
        anyhow::ensure!(
            token.is_empty() || crate::ntfy_token::valid(&token),
            "An ntfy token is 1–256 printable characters without spaces or quotes"
        );
        self.ntfy
            .try_send(ntfy::Job::Token(token))
            .map_err(|_| anyhow::anyhow!("The ntfy worker is busy; save the token again"))?;
        Ok(Outcome::Reply(Response::Ok))
    }

    /// Whether an OS alert sends, with the reason for diagnostics.
    fn os_alert_decision(&self, session: &str) -> (bool, &'static str) {
        let focused = *relock(&self.focused);
        let window_focused = focused.0 && focused.1.elapsed() <= Duration::from_secs(4);
        let focused_session = relock(&self.focused_session)
            .as_ref()
            .map(|(id, _)| id.clone());
        if window_focused {
            match focused_session.as_deref() {
                Some(id) if id == session => (false, "suppressed (focused pane)"),
                Some(_) => (false, "suppressed (another pane focused)"),
                None => (false, "suppressed (window focused)"),
            }
        } else {
            (true, "sent")
        }
    }
}

/// A new notice as the phone relay pushes it. The summary is included; the
/// engine uses it only when notice text is opted in.
fn push_notice_item(state: &State, id: &str) -> Option<terminator_relay_proto::app::NoticeItem> {
    let notice = state.notifications.iter().find(|n| n.id == id)?;
    let session = state.sessions.iter().find(|s| s.id == notice.session_id)?;
    let project = state
        .projects
        .iter()
        .find(|p| p.id == session.project_id)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == notice.invocation_id)
        .map(|a| a.kind.clone())
        .unwrap_or_else(|| "agent".to_owned());
    let state_name = serde_json::to_value(notice.state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    Some(terminator_relay_proto::app::NoticeItem {
        id: notice.id.clone(),
        agent,
        project,
        project_id: None,
        state: state_name,
        created_ms: notice.created.saturating_mul(1000),
        text: Some(crate::remote_reply::api::clean_text(&notice.summary)),
        permission: None,
        session: None,
    })
}
