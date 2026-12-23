//! GUI-only prepared sidebar data. Snapshot/presentation changes invalidate the
//! indexes; scrolling, selection and expansion reuse the same immutable data.
mod explorer;
mod index;
mod nesting;

use crate::{
    App,
    preferences::{self, HistoryGroup, HistoryInput, HistorySort, ProjectSort, VisibleProjects},
    sidebar_ui::{NoticeGroup, group_notices},
};

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};
use terminator_core::{Notification, Session, TerminalNotice};

#[derive(PartialEq, Eq)]
struct Stamp {
    generation: u64,
    projects: (usize, usize, usize),
    worktrees: (usize, usize, usize),
    terminal_notices: (usize, usize, usize),
}

#[derive(Default)]
pub(crate) struct Cache {
    stamp: Option<Stamp>,
    index: Arc<Index>,
    projects: Option<(ProjectKey, Arc<Vec<Arc<terminator_core::Project>>>)>,
    history: Option<(HistorySort, String, Arc<Vec<HistoryGroup>>)>,
    unread: Option<(Option<String>, Arc<Vec<NoticeGroup>>)>,
    live_rows: Option<(LiveKey, Arc<LiveRows>)>,
    pub git: Option<Arc<crate::sidebar_ui::PreparedGit>>,
    pub explorer: Option<ExplorerCache>,
    pub files_revision: u64,
}
#[derive(Default)]
pub(crate) struct Index {
    pub sessions: HashMap<String, Arc<Session>>,
    pub by_project: HashMap<String, Vec<Arc<Session>>>,
    pub terminal_notes: HashMap<String, TerminalNotice>,
    pub live_counts: HashMap<String, usize>,
    pub worktree_states: HashMap<String, (bool, bool)>,
    /// Live agents per project by hook state (row state counters).
    pub state_counts: HashMap<String, crate::agent_presence::StateCounts>,
    pub history_brands: HashMap<(String, String), (&'static str, String)>,
    pub kinds: HashMap<String, Vec<String>>,
    pub pending: Vec<Notification>,
    pub pending_groups: Vec<NoticeGroup>,
    pub terminal_pending: Vec<TerminalNotice>,
    /// Sessions with an unread pending notice, waiting ones included.
    pub unread_count: usize,
    /// Sessions whose agent waits for the user.
    pub waiting_count: usize,
    /// Live sessions whose agent hook state is Running.
    pub working_count: usize,
    /// Live sessions whose agent hook state is Completed.
    pub done_count: usize,
    pub terminal_layout_keys: HashMap<String, u64>,
    pub resumable: Vec<Session>,
    pub children: HashMap<String, Vec<Arc<terminator_core::Project>>>,
    pub parents: HashMap<String, Vec<String>>,
    pub managed: HashSet<String>,
}
#[derive(PartialEq, Eq)]
struct ProjectKey {
    missing: HashSet<String>,
    hidden: HashSet<String>,
    sort: ProjectSort,
    pinned: HashSet<String>,
    manual: Vec<String>,
    filter: String,
    activity: HashMap<String, u64>,
}
/// All-live search text, agent kind and state filter the rows were built for.
type LiveKey = (String, String, preferences::AgentStateFilter);
#[derive(Default)]
pub(crate) struct LiveRows {
    pub groups: Vec<(Arc<terminator_core::Project>, Vec<Arc<Session>>)>,
    pub unverified: Vec<Arc<Session>>,
}
pub(crate) struct ExplorerCache {
    pub revision: u64,
    pub root: PathBuf,
    pub expanded: HashSet<PathBuf>,
    pub ignored: bool,
    pub flat: bool,
    pub view: crate::preferences::ExplorerView,
    pub query: String,
    /// `NameFilterState::answer` the rows were built with.
    pub names_answer: u64,
    pub reveal_file: Option<PathBuf>,
    pub rows: Arc<Vec<ExplorerRow>>,
    pub dirs: Vec<PathBuf>,
}
pub(crate) struct ExplorerRow {
    pub entry: Option<terminator_git::Entry>,
    pub path: PathBuf,
    pub label: String,
    pub depth: usize,
    /// Compact folder row (`a/b/c`): every folder in the chain, top
    /// first; `path` and `entry` are the deepest. Empty for plain rows.
    pub chain: Vec<PathBuf>,
    /// A folder the name filter keeps open because something inside
    /// it matches.
    pub filtered_open: bool,
    /// A file with nested files under it (File nesting).
    pub nests: bool,
}
impl Cache {
    pub fn clear_files(&mut self) {
        self.files_revision = self.files_revision.wrapping_add(1);
        self.explorer = None;
        self.git = None;
    }
}
impl App {
    pub(crate) fn sidebar_index(&self) -> Arc<Index> {
        self.sidebar_index_at(crate::now())
    }

    pub(crate) fn cached_projects(&self) -> Arc<Vec<Arc<terminator_core::Project>>> {
        self.sidebar_index();
        let pinned: HashSet<String> = self
            .preferences
            .project_styles
            .iter()
            .filter(|(_, style)| style.pinned)
            .map(|(id, _)| id.clone())
            .collect();
        let mut cache = self.sidebar_cache.borrow_mut();
        if let Some((key, rows)) = &cache.projects
            && key.hidden == self.preferences.hidden_projects
            && key.missing == self.missing_projects
            && key.sort == self.preferences.project_sort
            && key.pinned == pinned
            && key.manual == self.preferences.project_order
            && key.filter == self.preferences.project_filter
            && key.activity == self.preferences.project_activity
        {
            return Arc::clone(rows);
        }
        let rows: Arc<Vec<Arc<terminator_core::Project>>> = Arc::new(
            preferences::sort_visible_projects(VisibleProjects {
                projects: &self.state.projects,
                hidden: &self.preferences.hidden_projects,
                sort: self.preferences.project_sort,
                pinned: &pinned,
                manual: &self.preferences.project_order,
                filter: &self.preferences.project_filter,
                activity: &self.preferences.project_activity,
                sessions: &self.state.sessions,
                agents: &self.state.agents,
                notifications: &self.state.notifications,
                terminal_notices: &self.state.terminal_notices,
            })
            .into_iter()
            .filter(|project| self.project_available(&project.id))
            .map(|p| self.sidebar_project(p))
            .collect(),
        );
        cache.projects = Some((
            ProjectKey {
                missing: self.missing_projects.clone(),
                hidden: self.preferences.hidden_projects.clone(),
                sort: self.preferences.project_sort,
                pinned,
                manual: self.preferences.project_order.clone(),
                filter: self.preferences.project_filter.clone(),
                activity: self.preferences.project_activity.clone(),
            },
            Arc::clone(&rows),
        ));
        rows
    }
    pub(crate) fn cached_history(&self) -> Arc<Vec<HistoryGroup>> {
        let index = self.sidebar_index();
        let mut cache = self.sidebar_cache.borrow_mut();
        if let Some((sort, filter, rows)) = &cache.history
            && *sort == self.preferences.history_sort
            && *filter == self.preferences.history_filter
        {
            return Arc::clone(rows);
        }
        let rows = Arc::new(preferences::sort_history(HistoryInput {
            projects: self.state.projects.clone(),
            sessions: &index.resumable,
            agents: &self.state.agents,
            notifications: &self.state.notifications,
            terminal_notices: &self.state.terminal_notices,
            sort: self.preferences.history_sort,
            filter: &self.preferences.history_filter,
        }));
        cache.history = Some((
            self.preferences.history_sort,
            self.preferences.history_filter.clone(),
            Arc::clone(&rows),
        ));
        rows
    }
    pub(crate) fn cached_live_rows(&self) -> Arc<LiveRows> {
        let index = self.sidebar_index();
        let query = self.preferences.agents_search.trim().to_lowercase();
        let kind = &self.preferences.agents_filter;
        let state = self.preferences.agents_state;
        let mut cache = self.sidebar_cache.borrow_mut();
        if let Some(((old_query, old_kind, old_state), rows)) = &cache.live_rows
            && *old_query == query
            && old_kind == kind
            && *old_state == state
        {
            return Arc::clone(rows);
        }
        let mut live: HashMap<String, Vec<Arc<Session>>> = HashMap::new();
        let mut rows = LiveRows::default();
        for session in self.state.sessions.iter().filter(|s| s.lifecycle.live()) {
            let presented = self.present_session(&session.id);
            if !presented.live && presented.lifecycle.is_none() {
                continue;
            }
            if !state.matches(presented.lifecycle) {
                continue;
            }
            let kinds = if presented.live {
                &presented.detected_kinds
            } else {
                index
                    .kinds
                    .get(&session.id)
                    .map(Vec::as_slice)
                    .unwrap_or_default()
            };
            if !kind.is_empty() && !kinds.iter().any(|k| k == kind) {
                continue;
            }
            if !query.is_empty() {
                let project = self
                    .state
                    .projects
                    .iter()
                    .find(|p| p.id == session.project_id)
                    .map(|p| p.name.as_str())
                    .unwrap_or_default();
                let mut haystack =
                    format!("{} {project} {}", session.label, presented.status_label)
                        .to_lowercase();
                for kind in kinds {
                    haystack.push(' ');
                    haystack.push_str(&terminator_core::agents::display_name(kind).to_lowercase());
                }
                if !query.split_whitespace().all(|word| haystack.contains(word)) {
                    continue;
                }
            }
            let Some(session) = index.sessions.get(&session.id).map(Arc::clone) else {
                continue;
            };
            if presented.live {
                live.entry(session.project_id.clone())
                    .or_default()
                    .push(session);
            } else {
                rows.unverified.push(session);
            }
        }
        for project in &self.state.projects {
            if let Some(sessions) = live.remove(&project.id) {
                rows.groups.push((self.sidebar_project(project), sessions));
            }
        }
        let rows = Arc::new(rows);
        cache.live_rows = Some(((query, kind.clone(), state), Arc::clone(&rows)));
        rows
    }
    pub(crate) fn cached_unread_groups(&self) -> Arc<Vec<NoticeGroup>> {
        let index = self.sidebar_index();
        let mut cache = self.sidebar_cache.borrow_mut();
        if let Some((selected, rows)) = &cache.unread
            && *selected == self.unread_selected
        {
            return Arc::clone(rows);
        }
        let mut notices: Vec<_> = index
            .pending
            .iter()
            .filter(|n| !n.read || self.unread_selected.as_deref() == Some(n.id.as_str()))
            .cloned()
            .collect();
        notices.sort_by_key(|n| std::cmp::Reverse(n.created));
        let rows = Arc::new(group_notices(notices));
        cache.unread = Some((self.unread_selected.clone(), Arc::clone(&rows)));
        rows
    }
}
