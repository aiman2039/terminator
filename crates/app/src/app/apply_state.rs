use std::collections::HashSet;
use terminator_core::*;

use super::super::*;
struct RefocusAfterEndedInput<'a> {
    state: &'a State,
    ended: &'a Session,
    old_group: Option<String>,
    anchors: Vec<Tab>,
}

impl App {
    pub(crate) fn apply_state(&mut self, mut state: State) {
        for remote in &state.remote_projects {
            if !state.projects.iter().any(|p| p.id == remote.id) {
                state.projects.push(crate::remote_ui::projection(remote));
            }
        }
        if observation_is_stale(&self.state, &state) {
            return;
        }
        self.project_names.base = state
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        crate::sidebar_ui::apply_project_names(
            &mut state.projects,
            &self.preferences.project_styles,
        );
        // Failed owners can only supply an older on-disk snapshot. Keep their
        // last observed records while publishing the new unavailability status.
        self.merge_unavailable_generations(&mut state);
        // An async poll may have begun before a creation/mutation acknowledgment.
        // Never replace a newer owner/catalog observation with that older result.
        // A stale historical owner must not drop an active owner's session exit.
        if self.state_loaded && inventory_is_stale(&self.state, &state) {
            return;
        }
        self.publish_state(state);
    }

    fn merge_unavailable_generations(&mut self, state: &mut State) {
        let unavailable: HashSet<_> = state
            .generations
            .iter()
            .filter(|incoming| {
                incoming.error.is_some()
                    && self.state.generations.iter().any(|current| {
                        current.owner.id == incoming.owner.id
                            && current.revision > incoming.revision
                    })
            })
            .map(|health| health.owner.id.clone())
            .collect();
        if !unavailable.is_empty() {
            self.apply_unavailable_merge(state, &unavailable);
        }
    }

    fn publish_state(&mut self, mut state: State) {
        let connected = daemon_connection::active_service_available(&state);
        for session in &state.sessions {
            let recovered = state.generations.iter().any(|health| {
                health.owner.id == session.generation
                    && health.error.is_none()
                    && health.owner.status != generations::Status::Retired
                    && self.state.generations.iter().any(|previous| {
                        previous.owner.id == health.owner.id && previous.error.is_some()
                    })
            });
            if recovered {
                self.attach_budget.remove(&session.id);
                self.attach_error.remove(&session.id);
            }
        }
        if connected {
            self.error.clear_kind(StatusKind::Connection);
        }
        if state.generation != self.state.generation
            || state.attachment_helper_available == Some(true)
        {
            self.installation_error = None;
            self.error.clear_kind(StatusKind::Helper);
        }
        self.connected = connected;
        let initial = !self.state_loaded;
        self.state_loaded = true;
        let ended_sessions = self.reconcile_projects(&state, initial);
        self.retire_ended_sessions(&state, ended_sessions);
        shortcuts::fill_moved_defaults(&mut state.settings.keybindings);
        shortcuts::fill_defaults(&mut state.settings.keybindings);
        self.lsp.set_server_overrides(&state.settings.lsp_servers);
        self.lsp.set_spell_enabled(state.settings.spell_check);
        self.preferences.markdown_modes.retain(|sid, _| {
            state
                .sessions
                .iter()
                .any(|s| &s.id == sid && markdown::available(s))
        });
        self.sidebar_projects
            .get_mut()
            .retain(|id, _| state.projects.iter().any(|p| &p.id == id));
        self.rebase_settings_draft(&state.settings);
        if state.degraded.is_none() {
            // A cleared health note that comes back later is news again.
            self.dismissed_degraded = None;
        }
        self.state = state;
        self.prune_terminal_folders();
        self.prune_task_bases();
        self.prune_composer_drafts();
        self.reconcile_presentations();
        self.migrate_attention();
        self.migrate_keymap();
        if initial && !self.preferences.ide_strip_migrated {
            // First state load ever, under IDE layout (the default for
            // fresh preferences): main-dock shells belong in the terminal
            // strip. Later loads and launches must not re-move shells the
            // user put in the main pane.
            self.preferences.ide_strip_migrated = true;
            if self.preferences.ide_mode {
                self.move_shells_to_strip();
                self.note_focus_baselines();
                self.save_layouts();
            }
        }

        if self.preferences_writable
            && !self.preferences.typography_migrated
            && !self.migration_requested
        {
            self.migration_requested = true;
            let _ = self.jobs.send(Job::MigrateTypography);
        }
    }

    fn reconcile_projects(&mut self, state: &State, initial: bool) -> Vec<Session> {
        let removed_projects: HashSet<_> = state
            .worktrees
            .iter()
            .filter(|worktree| worktree.removed)
            .map(|worktree| worktree.project_id.as_str())
            .collect();
        self.terminal_context.retain(|project, sid| {
            !removed_projects.contains(project.as_str())
                && state.sessions.iter().any(|session| {
                    &session.id == sid
                        && &session.project_id == project
                        && session.kind == SessionKind::Shell
                        && session.lifecycle.live()
                })
        });
        let ended_sessions: Vec<_> = state
            .sessions
            .iter()
            .filter(|session| {
                session.lifecycle == Lifecycle::Ended
                    && (initial
                        || self
                            .state
                            .sessions
                            .iter()
                            .any(|old| old.id == session.id && old.lifecycle.live()))
            })
            .cloned()
            .collect();
        let available_projects: Vec<_> = state
            .projects
            .iter()
            .filter(|project| !removed_projects.contains(project.id.as_str()))
            .cloned()
            .collect();
        for p in &available_projects {
            if !self.layouts.contains_key(&p.id) {
                let dock = match Workspace::load(p.layout.clone()) {
                    Ok(workspace) => workspace,
                    Err(error) => {
                        self.error.set(format!(
                            "{}: {error:#}. Layout will not be overwritten.",
                            p.name
                        ));
                        self.layout_readonly.insert(p.id.clone());
                        Workspace::empty()
                    }
                };
                self.layout_saved.insert(p.id.clone(), p.layout.to_string());
                self.layouts.insert(p.id.clone(), dock);
            }
        }
        self.reconcile_project_inventory(&available_projects);
        if self.selected.as_ref().is_some_and(|project| {
            self.missing_projects.contains(project)
                && !state
                    .sessions
                    .iter()
                    .any(|session| &session.project_id == project && session.lifecycle.live())
        }) {
            self.selected = None;
            self.clear_focus();
        }
        ended_sessions
    }

    fn retire_ended_sessions(&mut self, state: &State, ended_sessions: Vec<Session>) {
        let removed_projects: HashSet<_> = state
            .worktrees
            .iter()
            .filter(|worktree| worktree.removed)
            .map(|worktree| worktree.project_id.as_str())
            .collect();
        for ended in &ended_sessions {
            self.retire_ended_session(state, ended);
        }
        if self.selected.is_none() {
            self.selected = state
                .selected_project
                .clone()
                .filter(|id| {
                    !self.preferences.hidden_projects.contains(id)
                        && !removed_projects.contains(id.as_str())
                        && (!self.missing_projects.contains(id)
                            || state
                                .sessions
                                .iter()
                                .any(|s| &s.project_id == id && s.lifecycle.live()))
                        && state.projects.iter().any(|project| &project.id == id)
                })
                .or_else(|| {
                    state
                        .projects
                        .iter()
                        .find(|p| {
                            !self.preferences.hidden_projects.contains(&p.id)
                                && !removed_projects.contains(p.id.as_str())
                                && (!self.missing_projects.contains(&p.id)
                                    || state
                                        .sessions
                                        .iter()
                                        .any(|s| s.project_id == p.id && s.lifecycle.live()))
                        })
                        .map(|p| p.id.clone())
                });
        }
    }

    fn retire_ended_session(&mut self, state: &State, ended: &Session) {
        if self
            .rename_session
            .as_ref()
            .is_some_and(|(sid, _)| sid == &ended.id)
        {
            self.clear_session_rename();
        }

        #[cfg(feature = "test-support")]
        if std::env::var_os("TERMINATOR_CAPTURE_PATH").is_some() {
            crate::console::Console::err(format_args!("Fixture ended {:?}", ended.kind));
        }
        let was_active = self.active_session.as_ref() == Some(&ended.id);
        let old_group = self
            .layouts
            .get(&ended.project_id)
            .and_then(|workspace| {
                workspace.tabs.iter().find(|tab| {
                    tab.layout
                        .find_tab(&Tab::Terminal(ended.id.clone()))
                        .is_some()
                })
            })
            .map(|tab| tab.id.clone());
        let anchors = self.editor_origins.remove(&ended.id).unwrap_or_default();
        self.remove_tab(&ended.id);
        if was_active && self.selected.as_ref() == Some(&ended.project_id) {
            self.refocus_after_ended(RefocusAfterEndedInput {
                state,
                ended,
                old_group,
                anchors,
            });
        }
    }

    fn apply_unavailable_merge(&mut self, state: &mut State, unavailable: &HashSet<String>) {
        let sessions: HashSet<_> = state
            .sessions
            .iter()
            .chain(&self.state.sessions)
            .filter(|session| unavailable.contains(&session.generation))
            .map(|session| session.id.clone())
            .collect();
        state
            .sessions
            .retain(|session| !unavailable.contains(&session.generation));
        state.sessions.extend(
            self.state
                .sessions
                .iter()
                .filter(|session| unavailable.contains(&session.generation))
                .cloned(),
        );
        state
            .agents
            .retain(|agent| !sessions.contains(&agent.session_id));
        state.agents.extend(
            self.state
                .agents
                .iter()
                .filter(|agent| sessions.contains(&agent.session_id))
                .cloned(),
        );
        state
            .notifications
            .retain(|notice| !sessions.contains(&notice.session_id));
        state.notifications.extend(
            self.state
                .notifications
                .iter()
                .filter(|notice| sessions.contains(&notice.session_id))
                .cloned(),
        );
        state
            .alert_traces
            .retain(|session, _| !sessions.contains(session));
        for (session, traces) in &self.state.alert_traces {
            if sessions.contains(session) {
                state.alert_traces.insert(session.clone(), traces.clone());
            }
        }
        state
            .terminal_notices
            .retain(|notice| !sessions.contains(&notice.session_id));
        state.terminal_notices.extend(
            self.state
                .terminal_notices
                .iter()
                .filter(|notice| sessions.contains(&notice.session_id))
                .cloned(),
        );
        for incoming in &mut state.generations {
            if unavailable.contains(&incoming.owner.id)
                && let Some(current) = self
                    .state
                    .generations
                    .iter()
                    .find(|current| current.owner.id == incoming.owner.id)
            {
                incoming.revision = current.revision;
                incoming.live_sessions = current.live_sessions;
                incoming.capabilities.clone_from(&current.capabilities);
                incoming.helper.clone_from(&current.helper);
            }
        }
        if state.generation == self.state.generation && unavailable.contains(&state.generation) {
            state.revision = self.state.revision;
            state.capabilities.clone_from(&self.state.capabilities);
            state.attachment_helper_available = self.state.attachment_helper_available;
            state
                .attachment_helper_executable
                .clone_from(&self.state.attachment_helper_executable);
        }
    }

    fn refocus_after_ended(&mut self, input: RefocusAfterEndedInput<'_>) {
        let RefocusAfterEndedInput {
            state,
            ended,
            old_group,
            anchors,
        } = input;
        let Some(dock) = self.layouts.get_mut(&ended.project_id) else {
            return;
        };
        let live_tab = |tab: &Tab| match tab {
            Tab::Terminal(sid) => state
                .sessions
                .iter()
                .any(|s| &s.id == sid && s.lifecycle.live()),
            Tab::Diff { .. }
            | Tab::Image { .. }
            | Tab::Document { .. }
            | Tab::Browser { .. }
            | Tab::Player
            | Tab::NativeEditor { .. }
            | Tab::CommitLog { .. }
            | Tab::Blame { .. }
            | Tab::RevisionDiff { .. }
            | Tab::FileHistory { .. }
            | Tab::Merge { .. }
            | Tab::ChangesDiff { .. }
            | Tab::Vnc { .. }
            | Tab::RemoteApp { .. }
            | Tab::Chat { .. } => true,
        };
        let survives = old_group
            .as_ref()
            .is_some_and(|id| dock.tabs.iter().any(|tab| &tab.id == id));
        if survives {
            if let Some(group) = old_group {
                dock.active = group;
            }
        } else if let Some(tab) = anchors
            .iter()
            .find(|tab| live_tab(tab) && dock.contains(tab))
        {
            dock.activate_containing(tab);
        }
        let target = if survives {
            anchors
                .iter()
                .filter(|tab| live_tab(tab))
                .find_map(|tab| dock.find_tab(tab))
        } else {
            None
        }
        .or_else(|| {
            dock.active_pane()
                .filter(|tab| live_tab(tab))
                .and_then(|tab| dock.find_tab(tab))
        })
        .or_else(|| {
            dock.iter_all_tabs()
                .find(|(_, tab)| live_tab(tab))
                .map(|(path, _)| path)
        });
        if let Some(path) = target {
            let _ = dock.set_active_tab(path);
            dock.set_focused_node_and_surface(path.node_path());
            let focused = dock
                .leaf(path.node_path())
                .ok()
                .and_then(|leaf| leaf.tabs.get(leaf.active.0))
                .cloned();
            self.focus_pane(focused.as_ref());
        }
    }
}
