//! Agent hook events: validation, deduplication, agent records, and notifications.
// sarah-allow-file(large_file): hook validation and state transitions share one model impl
use super::*;
use crate::remote_relay::PromptSignal;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalNotice {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub body: String,
    pub created: u64,
    pub dismissed: bool,
}

impl State {
    /// An agent quota alert in the Agents inbox. Its own opt-in in the GUI,
    /// so the terminal notice setting does not apply.
    pub fn quota_notice(
        &mut self,
        session: &str,
        title: &str,
    ) -> Result<Option<String>, StateError> {
        self.require_live_session(session)?;
        self.push_terminal_notice(session, title, "")
    }

    // sarah-allow(large_function): one hook event validates, deduplicates and updates all state in order
    pub fn apply_hook(&mut self, mut e: HookEvent) -> Result<Option<String>, StateError> {
        if e.parent_invocation_id.is_some() && e.subagent_id.is_some() {
            e.agent_invocation_id = e.effective_invocation_id();
        }
        self.validate_hook_event(&e)?;
        let existing = self.hook_existing(&e);
        if self.hook_should_skip(&e, existing) {
            return Ok(None);
        }
        // Exact duplicate deliveries must not change either the inbox or the
        // phone gate. A conflicting body under the same request ID is not a
        // duplicate: it is recorded and the phone gate withholds answers.
        if self.exact_duplicate_notification(&e) {
            return Ok(None);
        }
        let existing_state = existing.and_then(|i| self.agents.get(i)).map(|a| a.state);
        if matches!(e.prompt, Some(PromptSignal::Open { .. }))
            && matches!(
                existing_state,
                Some(AgentState::Completed | AgentState::Failed | AgentState::Stopped)
            )
        {
            // A late or replayed Open after the turn ended must not reopen
            // the wait or offer phone Allow again.
            return Ok(None);
        }
        let conflicting_request = matches!(e.prompt, Some(PromptSignal::Open { .. }))
            && e.request_id.as_ref().is_some_and(|request| {
                let incoming_key = match &e.prompt {
                    Some(PromptSignal::Open { key, .. })
                        if e.state == AgentState::WaitingPermission =>
                    {
                        Some(key.as_str())
                    }
                    _ => None,
                };
                self.notifications.iter().any(|n| {
                    !n.resolved
                        && !n.dismissed
                        && n.session_id == e.terminal_session_id
                        && n.invocation_id == e.agent_invocation_id
                        && n.request_id.as_ref() == Some(request)
                        && !(n.state == e.state
                            && n.summary == e.summary
                            && n.details == e.details
                            && n.prompt_key.as_deref() == incoming_key
                            && match (&n.turn_id, &e.turn_id) {
                                (Some(old), Some(new)) => old == new,
                                _ => true,
                            })
                })
            });
        let mut idle_completion = false;
        if e.idle_reminder {
            // An idle reminder never replaces a pending question or
            // permission, never reports WaitingInput, and never raises a
            // completion alert. A stale Running record may finish quietly
            // only when no wait is open.
            if existing_state == Some(AgentState::Running) && !self.run_has_open_wait(&e) {
                idle_completion = true;
            } else {
                return Ok(None);
            }
        }
        // A stale idle after a failure must not erase the failure or close
        // its notice. A real turn starts with Running/UserPromptSubmit first.
        if e.state == AgentState::Completed
            && existing_state == Some(AgentState::Failed)
            && e.prompt.is_none()
            && e.parent_invocation_id.is_none()
        {
            return Ok(None);
        }
        if e.prompt == Some(PromptSignal::Reminder) {
            // A late permission notification never reopens an ended turn,
            // duplicates a real open request, or replaces a pending question.
            // Without a matching request it is a passive alert.
            if matches!(
                existing_state,
                Some(
                    AgentState::WaitingInput
                        | AgentState::WaitingPermission
                        | AgentState::Unknown
                        | AgentState::Completed
                        | AgentState::Failed
                        | AgentState::Stopped
                )
            ) || self.run_has_open_permission(&e)
            {
                return Ok(None);
            }
        }
        let open_request = matches!(e.prompt, Some(PromptSignal::Open { .. }));
        let child_completion = e.parent_invocation_id.is_some() && e.state == AgentState::Completed;
        let quiet_completion = e.parent_invocation_id.is_none()
            && e.state == AgentState::Completed
            && self.agents.iter().any(|a| {
                a.session_id == e.terminal_session_id
                    && a.parent_invocation_id.as_deref() == Some(e.agent_invocation_id.as_str())
                    && matches!(
                        a.state,
                        AgentState::Running
                            | AgentState::WaitingInput
                            | AgentState::WaitingPermission
                    )
            });
        self.record_hook_event(&e);
        let repeated_state = existing_state == Some(e.state)
            && e.request_id.is_none()
            && !open_request
            && !e.idle_reminder;
        self.upsert_hook_agent(&e, existing);
        if existing.is_none() {
            self.cap_agents();
        }
        self.record_agent_usage(&e);
        if existing.is_none()
            && matches!(e.state, AgentState::Unknown | AgentState::Running)
            && e.parent_invocation_id.is_none()
        {
            self.resolve_superseded_notifications(&e);
        }
        self.resolve_hook_notifications(&e);
        self.revision = self.revision.saturating_add(1);
        if conflicting_request {
            if let Some(request) = &e.request_id {
                for n in &mut self.notifications {
                    if !n.resolved
                        && !n.dismissed
                        && n.session_id == e.terminal_session_id
                        && n.invocation_id == e.agent_invocation_id
                        && n.request_id.as_ref() == Some(request)
                    {
                        n.uncertain = true;
                    }
                }
            }
            return Ok(None);
        }
        if repeated_state
            || idle_completion
            || child_completion
            || quiet_completion
            || !e.state.actionable()
            || !self.settings.events.contains(&e.state)
        {
            return Ok(None);
        }
        Ok(self.push_hook_notification(e))
    }

    fn exact_duplicate_notification(&self, e: &HookEvent) -> bool {
        let Some(request) = &e.request_id else {
            return false;
        };
        let incoming_key = match &e.prompt {
            Some(PromptSignal::Open { key, .. }) if e.state == AgentState::WaitingPermission => {
                Some(key.as_str())
            }
            _ => None,
        };
        self.notifications.iter().any(|n| {
            n.session_id == e.terminal_session_id
                && n.invocation_id == e.agent_invocation_id
                && n.request_id.as_ref() == Some(request)
                && n.state == e.state
                && n.summary == e.summary
                && n.details == e.details
                && n.prompt_key.as_deref() == incoming_key
                && match (&n.turn_id, &e.turn_id) {
                    (Some(old), Some(new)) => old == new,
                    _ => true,
                }
        })
    }

    fn run_has_open_wait(&self, e: &HookEvent) -> bool {
        let root = e.agent_invocation_id.as_str();
        let session = e.terminal_session_id.as_str();
        let child_invocations: Vec<String> = self
            .agents
            .iter()
            .filter(|a| a.session_id == session && a.parent_invocation_id.as_deref() == Some(root))
            .map(|a| a.invocation_id.clone())
            .collect();
        self.notifications.iter().any(|n| {
            !n.dismissed
                && !n.resolved
                && n.session_id == session
                && (n.invocation_id == root || child_invocations.contains(&n.invocation_id))
                && matches!(
                    n.state,
                    AgentState::WaitingInput | AgentState::WaitingPermission
                )
        })
    }

    fn run_has_open_permission(&self, e: &HookEvent) -> bool {
        self.notifications.iter().any(|n| {
            !n.dismissed
                && !n.resolved
                && n.session_id == e.terminal_session_id
                && n.invocation_id == e.agent_invocation_id
                && n.state == AgentState::WaitingPermission
                && n.prompt_key.is_some()
        })
    }

    /// A usage-only event (`Request::HookUsage`): merges `usage` into an
    /// agent this state already knows. The event's state, summary, request,
    /// sequence and process are ignored: it never creates an agent and never
    /// changes lifecycle, notices, presence or notifications. Returns whether
    /// the usage changed.
    ///
    /// # Errors
    /// Fails for an invalid event or an unknown or stopped agent.
    pub fn apply_hook_usage(&mut self, e: &HookEvent) -> Result<bool, StateError> {
        self.validate_hook_event(e)?;
        let known = self
            .hook_existing(e)
            .and_then(|i| self.agents.get(i))
            .is_some_and(|a| a.state != AgentState::Stopped);
        if !known {
            return Err(StateError::UnknownAgent {
                session: e.terminal_session_id.clone(),
            });
        }
        let Some(usage) = e.usage.as_ref().filter(|u| !u.is_empty()) else {
            return Ok(false);
        };
        let entry = self
            .agent_usage
            .entry(e.agent_invocation_id.clone())
            .or_default();
        let before = entry.clone();
        entry.merge(usage);
        let changed = *entry != before;
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(changed)
    }

    fn validate_hook_event(&self, e: &HookEvent) -> Result<(), StateError> {
        if e.protocol_version != PROTOCOL_VERSION {
            return Err(StateError::UnsupportedHookVersion {
                version: e.protocol_version,
            });
        }
        if !self
            .sessions
            .iter()
            .any(|s| s.id == e.terminal_session_id && s.lifecycle.live())
        {
            return Err(StateError::UnknownOrEndedSession {
                session: e.terminal_session_id.clone(),
            });
        }
        if e.event_id.is_empty() || e.agent_invocation_id.is_empty() || e.agent_kind.is_empty() {
            return Err(StateError::MissingEventIdentity {
                session: e.terminal_session_id.clone(),
            });
        }
        if e.summary.len() > 4096
            || e.details.len() > 65536
            || e.event_id.len() > 256
            || e.agent_invocation_id.len() > 512
            || e.agent_kind.len() > 128
            || e.parent_invocation_id
                .as_ref()
                .is_some_and(|p| p.len() > 640)
            || e.subagent_name.as_ref().is_some_and(|n| n.len() > 128)
            || e.subagent_id.as_ref().is_some_and(|id| id.len() > 128)
            || e.turn_id.as_ref().is_some_and(|id| id.len() > 128)
            || e.request_id.as_ref().is_some_and(|r| r.len() > 512)
            || e.provider_session_id
                .as_ref()
                .is_some_and(|p| p.len() > 512)
            || e.resume.as_ref().is_some_and(resume_too_large)
            || e.prompt.as_ref().is_some_and(PromptSignal::too_large)
        {
            return Err(StateError::HookTooLarge {
                event: e.event_id.chars().take(256).collect(),
            });
        }
        Ok(())
    }

    fn hook_existing(&self, e: &HookEvent) -> Option<usize> {
        self.agents.iter().position(|a| {
            a.invocation_id == e.agent_invocation_id && a.session_id == e.terminal_session_id
        })
    }

    fn hook_should_skip(&self, e: &HookEvent, existing: Option<usize>) -> bool {
        if self.recent_events.contains(&e.event_id) {
            return true;
        }
        if let Some(i) = existing {
            let Some(a) = self.agents.get(i) else {
                return true;
            };
            if a.state == AgentState::Stopped {
                return true;
            }
            if let (Some(old), Some(new)) = (a.sequence, e.sequence)
                && new <= old
            {
                return true;
            }
        }
        false
    }

    fn record_hook_event(&mut self, e: &HookEvent) {
        self.recent_events.push(e.event_id.clone());
        if self.recent_events.len() > MAX_RECENT_EVENTS {
            self.recent_events.drain(
                ..self
                    .recent_events
                    .len()
                    .saturating_sub(MAX_RECENT_EVENTS / 2),
            );
        }
    }

    fn upsert_hook_agent(&mut self, e: &HookEvent, existing: Option<usize>) {
        let mut agent = existing
            .and_then(|i| self.agents.get(i).cloned())
            .unwrap_or(Agent {
                invocation_id: e.agent_invocation_id.clone(),
                session_id: e.terminal_session_id.clone(),
                kind: e.agent_kind.clone(),
                provider_session_id: None,
                state: AgentState::Unknown,
                sequence: None,
                updated: now(),
                resume: None,
                // A new invocation never inherits an earlier invocation's process link.
                process: None,
                parent_invocation_id: None,
                name: None,
            });
        agent.state = e.state;
        if e.parent_invocation_id.is_some() {
            agent
                .parent_invocation_id
                .clone_from(&e.parent_invocation_id);
        }
        if e.subagent_name.is_some() {
            agent.name.clone_from(&e.subagent_name);
        }
        // An unsequenced event keeps the last sequence so out-of-order
        // checks still reject older retries.
        if e.sequence.is_some() {
            agent.sequence = e.sequence;
        }
        agent.updated = now();
        // Link lifecycle to a detected process only after verifying the
        // helper-supplied identity against a fresh observation of the same
        // kind in the same terminal. Unlinked events keep existing delivery.
        if let Some(identity) = &e.process {
            let observed = now();
            if self.presence.iter().any(|p| {
                p.session_id == e.terminal_session_id
                    && p.outcome == agents::PresenceOutcome::Verified
                    && agents::observation_fresh(p.observed_at, observed)
                    && p.agents
                        .iter()
                        .any(|a| a.kind == e.agent_kind && a.process == *identity)
            }) {
                agent.process = Some(identity.clone());
            }
        }
        if e.provider_session_id.is_some() {
            agent.provider_session_id.clone_from(&e.provider_session_id);
        }
        if e.resume.is_some() {
            agent.resume.clone_from(&e.resume);
        }
        if let Some(i) = existing
            && let Some(slot) = self.agents.get_mut(i)
        {
            *slot = agent;
        } else {
            self.agents.push(agent);
        }
    }

    /// Bounds `agents` in a live daemon. Above `MAX_AGENTS`, drops the
    /// oldest records that no longer matter: not resumable, in a session
    /// that is no longer live (its hook events are refused, so a dropped
    /// record cannot come back), and with no pending notification.
    fn cap_agents(&mut self) {
        let excess = self.agents.len().saturating_sub(MAX_AGENTS);
        if excess == 0 {
            return;
        }
        let sessions = &self.sessions;
        let notifications = &self.notifications;
        let mut candidates: Vec<(u64, String, String)> = self
            .agents
            .iter()
            .filter(|a| {
                !a.resumable()
                    && !sessions
                        .iter()
                        .any(|s| s.id == a.session_id && s.lifecycle.live())
                    && !notifications.iter().any(|n| {
                        n.invocation_id == a.invocation_id
                            && n.session_id == a.session_id
                            && !(n.dismissed || n.resolved)
                    })
            })
            .map(|a| (a.updated, a.session_id.clone(), a.invocation_id.clone()))
            .collect();
        candidates.sort_unstable();
        candidates.truncate(excess);
        self.agents.retain(|a| {
            !candidates
                .iter()
                .any(|(_, s, i)| *s == a.session_id && *i == a.invocation_id)
        });
    }

    /// Keeps the newest model and mode each agent reported. Display only:
    /// never a lifecycle or notification source.
    fn record_agent_usage(&mut self, e: &HookEvent) {
        if let Some(usage) = e.usage.as_ref().filter(|u| !u.is_empty()) {
            self.agent_usage
                .entry(e.agent_invocation_id.clone())
                .or_default()
                .merge(usage);
        }
        if !self.agent_usage.is_empty() {
            let agents = &self.agents;
            self.agent_usage
                .retain(|id, _| agents.iter().any(|a| &a.invocation_id == id));
        }
    }

    /// A tool result closes only its own request. Turn end events and
    /// ClearAll close all notices of the run. A Running event closes input
    /// and passive permission notices only, never an open permission request.
    fn resolve_hook_notifications(&mut self, e: &HookEvent) {
        let run = |n: &Notification| {
            n.invocation_id == e.agent_invocation_id && n.session_id == e.terminal_session_id
        };
        let root_turn_end = e.parent_invocation_id.is_none()
            && (matches!(
                e.state,
                AgentState::Completed | AgentState::Failed | AgentState::Stopped
            ) || e.prompt == Some(PromptSignal::ClearAll));
        if root_turn_end {
            // A root Stop/ClearAll ends the whole turn, including pending
            // subagent requests owned by this root invocation.
            let root = e.agent_invocation_id.as_str();
            let session = e.terminal_session_id.as_str();
            let child_invocations: Vec<String> = self
                .agents
                .iter()
                .filter(|a| {
                    a.session_id == session && a.parent_invocation_id.as_deref() == Some(root)
                })
                .map(|a| a.invocation_id.clone())
                .collect();
            self.resolve_notifications_where(|n| {
                !n.resolved
                    && n.session_id == session
                    && (n.invocation_id == root || child_invocations.contains(&n.invocation_id))
            });
            return;
        }
        if matches!(
            e.state,
            AgentState::Completed | AgentState::Failed | AgentState::Stopped
        ) || e.prompt == Some(PromptSignal::ClearAll)
        {
            self.resolve_notifications_where(|n| run(n) && !n.resolved);
            return;
        }
        if let Some(PromptSignal::Close { key }) = &e.prompt {
            self.resolve_one_notification_where(|n| {
                run(n)
                    && !n.resolved
                    && !n.dismissed
                    && n.state == AgentState::WaitingPermission
                    && n.prompt_key.as_deref() == Some(key.as_str())
            });
            if let Some(request) = &e.request_id {
                self.resolve_one_notification_where(|n| {
                    run(n)
                        && !n.resolved
                        && !n.dismissed
                        && n.state == AgentState::WaitingInput
                        && n.request_id.as_ref() == Some(request)
                });
            }
            // This tool's close may not match an open real request; the
            // Running cleanup below still closes passive permission notices.
        }
        if matches!(e.prompt, Some(PromptSignal::Open { .. })) {
            // A real request supersedes an earlier passive permission notice
            // (notification-only alert) for this run.
            self.resolve_notifications_where(|n| {
                !n.resolved
                    && run(n)
                    && n.state == AgentState::WaitingPermission
                    && n.prompt_key.is_none()
            });
            return;
        }
        if e.state == AgentState::Running {
            self.resolve_notifications_where(|n| {
                !n.resolved
                    && run(n)
                    && ((e.question_resolved && n.state == AgentState::WaitingInput)
                        || (n.state == AgentState::WaitingInput && n.passive)
                        || (n.state == AgentState::WaitingPermission && n.prompt_key.is_none()))
            });
        }
    }

    /// A new hook-reported invocation that starts in a terminal supersedes
    /// earlier ones there: their open notices resolve even when the old run
    /// ended without a Stopped hook (crash, kill).
    fn resolve_superseded_notifications(&mut self, e: &HookEvent) {
        self.resolve_notifications_where(|n| {
            n.session_id == e.terminal_session_id && n.invocation_id != e.agent_invocation_id
        });
    }

    /// The session's process ended: no agent in it can still answer, so its
    /// open notices resolve. Session lifecycle only, never terminal text.
    pub fn resolve_session_notifications(&mut self, session: &str) {
        if self.resolve_notifications_where(|n| n.session_id == session) {
            self.revision = self.revision.saturating_add(1);
        }
    }

    fn resolve_one_notification_where(&mut self, matches: impl Fn(&Notification) -> bool) -> bool {
        let dismiss = self.settings.dismissal == Dismissal::OnResolve;
        let Some(n) = self
            .notifications
            .iter_mut()
            .find(|n| !n.resolved && matches(n))
        else {
            return false;
        };
        n.resolved = true;
        if dismiss {
            n.dismissed = true;
        }
        true
    }

    fn resolve_notifications_where(&mut self, matches: impl Fn(&Notification) -> bool) -> bool {
        let dismiss = self.settings.dismissal == Dismissal::OnResolve;
        let mut changed = false;
        for n in &mut self.notifications {
            if !n.resolved && matches(n) {
                n.resolved = true;
                if dismiss {
                    n.dismissed = true;
                }
                changed = true;
            }
        }
        changed
    }

    fn push_hook_notification(&mut self, e: HookEvent) -> Option<String> {
        let nid = id();
        let prompt_key = match &e.prompt {
            Some(PromptSignal::Open { key, .. }) if e.state == AgentState::WaitingPermission => {
                Some(key.clone())
            }
            _ => None,
        };
        let passive = (e.state == AgentState::WaitingPermission
            && e.prompt == Some(PromptSignal::Reminder))
            || (e.state == AgentState::WaitingInput && e.notification_only);
        self.notifications.push(Notification {
            id: nid.clone(),
            session_id: e.terminal_session_id,
            invocation_id: e.agent_invocation_id,
            request_id: e.request_id,
            state: e.state,
            summary: e.summary,
            details: e.details,
            created: now(),
            read: false,
            dismissed: false,
            resolved: false,
            snoozed_until: 0,
            prompt_key,
            turn_id: e.turn_id,
            passive,
            uncertain: false,
        });
        // Bound completed history; never silently discard pending attention.
        if self.notifications.len() > MAX_NOTIFICATIONS
            && let Some(i) = self
                .notifications
                .iter()
                .position(|n| n.dismissed || n.resolved)
        {
            self.notifications.remove(i);
        }
        Some(nid)
    }
}

/// Bounds the resume command a hook helper may persist.
fn resume_too_large(r: &Resume) -> bool {
    r.program.len() > 4096
        || r.args.len() > 64
        || r.args.iter().map(String::len).sum::<usize>() > 16384
}
