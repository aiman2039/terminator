//! Subagent (child) records of a root agent run and how they end.
//!
//! A child is seen through its own hook events (`agent_id`). Its end may
//! never arrive: hooks installed before `SubagentStop` was added, a lost
//! delivery, or a late tool event reordered after the stop. None of these
//! may keep the root's turn end quiet forever.
use super::*;

/// A child with no hook event for this long no longer keeps its root's
/// completion quiet, and the root's turn end marks it Completed. Ten
/// minutes covers a long tool call between two events of a live child.
pub(crate) const STALE_CHILD_SECS: u64 = 600;

impl Agent {
    /// A running or waiting subagent that reported recently: it still
    /// works for its root. Root records are never counted.
    #[must_use]
    pub fn active_child(&self, now: u64) -> bool {
        self.parent_invocation_id.is_some()
            && matches!(
                self.state,
                AgentState::Running | AgentState::WaitingInput | AgentState::WaitingPermission
            )
            && now.saturating_sub(self.updated) < STALE_CHILD_SECS
    }
}

impl State {
    /// A child that already ended returns to running or waiting only on its
    /// own `SubagentStart`. A tool event delivered after its stop is late.
    pub(super) fn late_child_event(&self, e: &HookEvent, existing: Option<AgentState>) -> bool {
        e.parent_invocation_id.is_some()
            && !e.subagent_start
            && matches!(
                existing,
                Some(AgentState::Completed | AgentState::Failed | AgentState::Stopped)
            )
            && !matches!(
                e.state,
                AgentState::Completed | AgentState::Failed | AgentState::Stopped
            )
    }

    /// Whether a recently active child of this root keeps the root's
    /// completion quiet (it still works and ends the turn later).
    pub(super) fn root_has_active_child(&self, e: &HookEvent, now: u64) -> bool {
        e.parent_invocation_id.is_none()
            && self.agents.iter().any(|a| {
                a.session_id == e.terminal_session_id
                    && a.parent_invocation_id.as_deref() == Some(e.agent_invocation_id.as_str())
                    && a.active_child(now)
            })
    }

    /// On a root turn end, ends the root's children that can no longer
    /// finish it: every running child when the root stopped (its process
    /// ended), otherwise stale ones whose stop was lost. Records that
    /// stayed running before this fix recover on the next root Stop.
    pub(super) fn end_lost_children(&mut self, e: &HookEvent, now: u64) {
        if e.parent_invocation_id.is_some()
            || !matches!(
                e.state,
                AgentState::Completed | AgentState::Failed | AgentState::Stopped
            )
        {
            return;
        }
        let all = e.state == AgentState::Stopped;
        for a in &mut self.agents {
            if a.session_id == e.terminal_session_id
                && a.parent_invocation_id.as_deref() == Some(e.agent_invocation_id.as_str())
                && matches!(
                    a.state,
                    AgentState::Running | AgentState::WaitingInput | AgentState::WaitingPermission
                )
                && (all || !a.active_child(now))
            {
                a.state = AgentState::Completed;
            }
        }
    }
}

#[cfg(test)]
#[path = "subagents_tests.rs"]
mod tests;
