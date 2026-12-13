//! Snapshot-derived sidebar index, rebuilt only when the stamp changes.
use super::{Index, Stamp};
use crate::{
    App, daemon_connection,
    sidebar_ui::{group_notices, notice_rank, terminal_notice_kind},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use terminator_core::{
    Agent, AgentState, Notification, Session, SessionKind, State, TerminalNotice,
};

impl App {
    /// Program status reports are terminal notices, outside the daemon's
    /// hook notification focus handling. Keep other terminal alerts separate.
    pub(crate) fn dismiss_terminal_reports(
        &mut self,
        session: &str,
        card: Option<&TerminalNotice>,
    ) {
        if !self
            .state
            .capabilities
            .iter()
            .any(|c| c == terminator_core::TERMINAL_NOTICES_CAPABILITY)
        {
            return;
        }
        let program = card.and_then(|n| terminal_notice_kind(&n.title).program);
        let mut ids = Vec::new();
        for notice in &mut self.state.terminal_notices {
            if notice.dismissed || notice.session_id != session {
                continue;
            }
            let source = terminal_notice_kind(&notice.title).program;
            let matches = match card {
                None => source.is_some(),
                Some(row) => row.id == notice.id || (program.is_some() && source == program),
            };
            if matches {
                notice.dismissed = true;
                ids.push(notice.id.clone());
            }
        }
        if !ids.is_empty() {
            self.sidebar_cache.get_mut().stamp = None;
            for id in ids {
                self.send(terminator_core::Request::DismissTerminalNotice { id });
            }
        }
    }

    pub(crate) fn sidebar_index_at(&self, moment: u64) -> Arc<Index> {
        let stamp = self.sidebar_stamp(moment);
        if self.sidebar_cache.borrow().stamp.as_ref() == Some(&stamp) {
            return Arc::clone(&self.sidebar_cache.borrow().index);
        }
        let mut index = Index::default();
        self.index_sessions(&mut index);
        index.add_agents(&self.state.agents);
        index.add_notifications(&self.state.notifications, moment);
        index.add_terminal_notices(&self.state.terminal_notices);
        index.add_worktree_children(&self.state);
        let index = Arc::new(index);
        let mut cache = self.sidebar_cache.borrow_mut();
        cache.stamp = Some(stamp);
        cache.index = Arc::clone(&index);
        cache.projects = None;
        cache.history = None;
        cache.unread = None;
        cache.live_rows = None;
        index
    }

    fn sidebar_stamp(&self, moment: u64) -> Stamp {
        let generation = self.presentations.borrow_mut().generation(
            &self.state,
            moment,
            self.services.presence_fresh(),
        );
        Stamp {
            generation,
            projects: (
                self.state.projects.as_ptr() as usize,
                self.state.projects.len(),
                self.state.projects.capacity(),
            ),
            worktrees: (
                self.state.worktrees.as_ptr() as usize,
                self.state.worktrees.len(),
                self.state.worktrees.capacity(),
            ),
            terminal_notices: (
                self.state.terminal_notices.as_ptr() as usize,
                self.state.terminal_notices.len(),
                self.state.terminal_notices.capacity(),
            ),
        }
    }

    fn index_sessions(&self, index: &mut Index) {
        let resumable: HashSet<_> = self
            .state
            .agents
            .iter()
            .filter(|a| a.resumable())
            .map(|a| a.session_id.as_str())
            .collect();
        for session in &self.state.sessions {
            let session = Arc::new(session.clone());
            index
                .sessions
                .insert(session.id.clone(), Arc::clone(&session));
            index
                .by_project
                .entry(session.project_id.clone())
                .or_default()
                .push(Arc::clone(&session));
            if !session.lifecycle.live() {
                if resumable.contains(session.id.as_str()) {
                    index.resumable.push(session.as_ref().clone());
                }
                continue;
            }
            if daemon_connection::session_owner_available(&self.state, &session) {
                self.index_live_session(index, &session);
            }
        }
    }

    fn index_live_session(&self, index: &mut Index, session: &Session) {
        let presented = self.present_session(&session.id);
        let flags = index
            .worktree_states
            .entry(session.project_id.clone())
            .or_default();
        match presented.lifecycle {
            Some(AgentState::WaitingInput | AgentState::WaitingPermission) => flags.0 = true,
            Some(AgentState::Running) => {
                flags.1 = true;
                index.working_count = index.working_count.saturating_add(1);
            }
            Some(AgentState::Completed) => {
                index.done_count = index.done_count.saturating_add(1);
            }
            _ => {}
        }
        if let Some(state) = presented.lifecycle {
            index
                .state_counts
                .entry(session.project_id.clone())
                .or_default()
                .add(state);
        }
        if session.kind == SessionKind::Editor {
            return;
        }
        let count = index
            .live_counts
            .entry(session.project_id.clone())
            .or_default();
        *count = count.saturating_add(1);
    }
}

impl Index {
    fn add_agents(&mut self, agents: &[Agent]) {
        for agent in agents {
            self.history_brands
                .entry((agent.session_id.clone(), agent.invocation_id.clone()))
                .or_insert_with(|| {
                    (
                        terminator_core::agents::icon_key(&agent.kind),
                        terminator_core::agents::display_name(&agent.kind).to_string(),
                    )
                });
            self.kinds
                .entry(agent.session_id.clone())
                .or_default()
                .push(agent.kind.clone());
        }
    }

    fn add_notifications(&mut self, notifications: &[Notification], now: u64) {
        for notice in notifications {
            if !notice.read && crate::sidebar_ui::notice_pending(notice, now) {
                self.unread_count = self.unread_count.saturating_add(1);
            }
            if !notice.dismissed
                && !notice.resolved
                && notice.snoozed_until <= now
                && self.sessions.contains_key(&notice.session_id)
            {
                self.pending.push(notice.clone());
            }
        }
        self.pending.sort_by_key(|n| {
            (
                n.resolved,
                notice_rank(n.state),
                std::cmp::Reverse(n.created),
            )
        });
        self.pending_groups = group_notices(self.pending.clone());
        // One waiting agent counts once, however many notices it raised.
        self.waiting_count = self
            .pending_groups
            .iter()
            .filter(|group| group.notices.iter().any(crate::sidebar_ui::notice_waiting))
            .count();
    }

    fn add_terminal_notices(&mut self, notices: &[TerminalNotice]) {
        use std::hash::{Hash, Hasher};
        for notice in notices {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            notice.id.hash(&mut hash);
            notice.title.hash(&mut hash);
            notice.body.hash(&mut hash);
            self.terminal_layout_keys
                .insert(notice.id.clone(), hash.finish());
            self.terminal_notes
                .insert(notice.session_id.clone(), notice.clone());
            if !notice.dismissed && self.sessions.contains_key(&notice.session_id) {
                self.terminal_pending.push(notice.clone());
            }
        }
        self.terminal_pending.reverse();
        // Reports arrive in append order. A later status replaces an
        // earlier one from the same program in the same terminal.
        let mut seen = HashSet::new();
        self.terminal_pending.retain(|n| {
            terminal_notice_kind(&n.title)
                .program
                .is_none_or(|program| seen.insert((n.session_id.clone(), program.to_owned())))
        });
    }

    fn add_worktree_children(&mut self, state: &State) {
        let projects_by_id: HashMap<_, _> =
            state.projects.iter().map(|p| (p.id.as_str(), p)).collect();
        self.managed = state
            .worktrees
            .iter()
            .filter(|w| !w.removed)
            .map(|w| w.project_id.clone())
            .collect();
        for project in &state.projects {
            if self.managed.contains(&project.id) {
                continue;
            }
            let children: Vec<_> = state
                .worktrees
                .iter()
                .filter(|w| {
                    !w.removed
                        && w.project_id != project.id
                        && (w.common_dir.starts_with(&project.path)
                            || w.common_dir.parent() == Some(project.path.as_path()))
                })
                .filter_map(|w| projects_by_id.get(w.project_id.as_str()))
                .map(|p| Arc::new((*p).clone()))
                .collect();
            for child in &children {
                self.parents
                    .entry(child.id.clone())
                    .or_default()
                    .push(project.id.clone());
            }
            self.children.insert(project.id.clone(), children);
        }
    }
}
