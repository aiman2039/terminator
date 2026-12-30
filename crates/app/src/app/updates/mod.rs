//! Drains queued [`Update`]s each frame and dispatches every one to a
//! topic handler in a submodule.

use std::time::{Duration, Instant};

use crate::*;

mod commit;
mod editors;
mod git;
mod notifications;
mod persistence;
mod pickers;
mod pty;
mod remote;
mod service;
mod sessions;
mod vnc;

use editors::ImageInput;
use git::{DirectoryPreviewInput, RefreshInput};
#[cfg(test)]
pub(crate) use service::service_failure_update;
use sessions::FloatCreatedInput;
pub(crate) use sessions::{PostCreate, PostCreateQueue};

impl App {
    pub(crate) fn process_updates(&mut self, ctx: &egui::Context) {
        let processing_started = Instant::now();
        self.drain_updates(ctx);
        crate::sidebar_ui::publish_perforce_run(ctx, self.git.perforce.progress());
        self.publish_sync_run(ctx);
        self.publish_known_pr(ctx);
        self.drain_pty_events(ctx);
        self.poll_merge_saves();
        self.ui_service_peak_ms = self
            .ui_service_peak_ms
            .max(processing_started.elapsed().as_secs_f64() * 1000.0);
    }

    fn drain_updates(&mut self, ctx: &egui::Context) {
        let mut budget = native_jobs::ResultBudget::new();
        loop {
            if !budget.next() {
                ctx.request_repaint();
                break;
            }
            if self.service_ready.is_empty() && self.poll_service_completion(ctx).is_break() {
                continue;
            }
            let Some(update) = self.next_update() else {
                break;
            };
            self.dispatch_update(ctx, update);
        }
    }

    /// Takes the next update: a fresh state snapshot first, then ready
    /// service results, service events, and finally worker updates.
    fn next_update(&mut self) -> Option<Update> {
        if let Some(state) = self
            .service_owner
            .snapshot
            .try_lock()
            .ok()
            .and_then(|mut state| state.take())
        {
            return Some(Update::State(state));
        }
        self.service_ready
            .pop_front()
            .or_else(|| self.service_owner.events.try_recv().ok())
            .or_else(|| self.updates.try_recv().ok())
    }

    // sarah-allow(large_function): flat dispatch, one single-call arm per Update variant
    fn dispatch_update(&mut self, ctx: &egui::Context, update: Update) {
        match update {
            #[cfg(test)]
            Update::TestBarrier(reply) => reply.send(()).unwrap_or_default(),
            Update::LayoutsPrepared(generation, layouts) => {
                self.handle_layouts_prepared(generation, layouts);
            }
            Update::LayoutSaved(project, text, result) => {
                self.handle_layout_saved(project, text, result);
            }
            Update::RadioCatalog(catalog) => self.player.radio_base = catalog,
            Update::InstallationRepaired(result) => self.handle_installation_repaired(result),
            Update::ExitDrained(id, serial) => self.handle_exit_drained(id, serial),
            Update::ExitSaved(id, result) => self.handle_exit_saved(ctx, id, result),
            Update::PreferencesSaved(result) => self.handle_preferences_saved(*result),
            Update::ResolvedTarget(key, target) => self.handle_resolved_target(key, target),
            Update::EditorsClosed(target, ids, result) => {
                self.editors_closed(target, ids, result);
            }
            #[cfg(test)]
            Update::UiRequest(request, reply, deadline) => reply
                .send(self.handle_ui_request(ctx, request, deadline))
                .unwrap_or_default(),
            Update::AsyncUiRequest(request, reply, deadline) => reply
                .send(self.handle_ui_request(ctx, request, deadline))
                .unwrap_or_default(),
            Update::Metadata(generation, data) => self.handle_metadata(generation, data),
            Update::Ports(update) => self.handle_ports(update),
            Update::Devices(update) => self.handle_devices(ctx, update),
            Update::Quota(read) => self.handle_quota(read),
            Update::Resources(sample) => self.resources = Some(sample),
            Update::OpenImage(project, path, after) => {
                self.open_gui_tab(project, Tab::Image { path }, after);
            }
            Update::OpenDocument(project, tab, after) => self.open_gui_tab(project, tab, after),
            Update::Table(path, generation, result) => {
                self.tables.loaded(&path, generation, result);
            }
            Update::Pdf(generation, result) => self.tables.pdfs.finished(ctx, generation, result),
            Update::FocusViewport(viewport) => Self::handle_focus_viewport(ctx, viewport),
            Update::RevealFileSession(session, project) => {
                self.handle_reveal_file_session(ctx, session, project);
            }
            Update::OpenNativeEditor(project, path, after) => {
                self.handle_open_native_editor(project, path, after);
            }
            Update::OpenBrowser(project, target, after) => {
                self.handle_open_browser(project, target, after);
            }
            Update::RemoteAdded(project, generation, result) => {
                self.handle_remote_added(project, generation, result);
            }
            Update::RemoteReply(project, operation, result) => {
                self.apply_remote_reply(project, operation, result);
            }
            Update::HostKeyScanned(ssh, result) => {
                self.onboard_host_key_scan(&ssh, &result);
                self.apply_host_key_scan(&ssh, result);
            }
            Update::HostKeyTrusted(ssh, result) => {
                self.onboard_host_key_trusted(&ssh, &result);
                self.apply_host_key_trust(&ssh, result);
            }
            Update::SshSignIn(ssh, update) => self.apply_sign_in(&ssh, update),
            Update::SshConfigHosts(generation, hosts) => {
                self.handle_ssh_config_hosts(generation, hosts);
            }
            Update::SshControlStatus(results) => self.apply_host_status(results),
            Update::Forwards(key, result) => self.apply_forwards(key, result),
            Update::RemoteAsset(project, path, after) => {
                self.handle_remote_asset(project, path, after);
            }
            Update::RemoteTransfer(project, id, result) => {
                self.apply_remote_transfer(project, id, result);
            }
            Update::VncTransfer(session, result) => self.handle_vnc_transfer(&session, result),
            Update::VncConnected(session, after) => {
                self.handle_vnc_connected(ctx, session, after);
            }
            Update::VncTabConnected(tab_id, result) => {
                self.handle_vnc_tab_connected(ctx, tab_id, result);
            }
            Update::VncFrame(session, result) => self.handle_vnc_frame(ctx, &session, result),
            Update::Chat(chat, request, result) => self.handle_chat(ctx, &chat, (request, result)),
            Update::RemoteApps(project, result) => self.handle_remote_apps(ctx, &project, result),
            Update::Image(path, generation, result) => self.handle_image(
                ctx,
                ImageInput {
                    path,
                    generation,
                    result,
                },
            ),
            Update::TestPickerClosed => self.picker.close(),
            Update::HookFeedback(message) => self.hook_feedback = Some(message),
            Update::HookStatus(status, statusline) => {
                self.hook_status = status;
                self.statusline_installed = Some(statusline);
            }
            Update::InstalledAgents(installed) => self.installed_agents = installed,
            Update::Appearance(file) => self.handle_appearance(ctx, *file),
            Update::Activation(notice) => self.handle_activation(ctx, notice),
            Update::AttentionMigrated(result) => self.handle_attention_migrated(result),
            Update::TypographyMigrated => self.preferences.typography_migrated = true,
            Update::IdleClosed(target, ids, result) => self.idle_closed(target, ids, result),
            Update::OpenedProject(state, project, generation) => {
                self.handle_opened_project(*state, project, generation);
            }
            Update::PickedProject(path, generation) => {
                self.handle_picked_project(path, generation);
            }
            Update::PickedPath { path, target } => self.handle_picked_path(path, target),
            Update::PickedAudio(paths) => self.handle_picked_audio(paths),
            Update::PickedVncFiles(paths) => self.vnc_import_files(paths),
            Update::PickedFile { path, project, cwd } => {
                self.handle_picked_file(path, project, cwd);
            }
            Update::State(state) => self.apply_state(*state),
            Update::ProjectDirectories(directories) => {
                self.apply_project_directories(directories);
            }
            Update::WorkspaceCreated(session, id, anchors) => {
                self.handle_workspace_created(session, id, anchors);
            }
            Update::Created(session, split, target, origin) => {
                self.handle_created(session, split, (target, origin));
            }
            Update::StripCreated(session, split, anchors) => {
                self.handle_strip_created(session, split, anchors);
            }
            Update::FloatCreated(session, viewport, split, anchors) => {
                self.handle_float_created(FloatCreatedInput {
                    session,
                    viewport,
                    split,
                    anchors,
                });
            }
            Update::Restored(session, old) => self.handle_restored(session, &old),
            Update::Text(key, text) => self.handle_text(key, text),
            Update::PhonePairing(reply) => self.phone_pairing.apply(reply),
            Update::RelayPairing(reply) => self.phone_pairing.relay.apply(*reply),
            Update::CommandBlocks(sid, blocks) => self.handle_command_blocks(sid, blocks),
            Update::LoadFailed(key, error) => self.handle_load_failed(key, error),
            Update::Diff(key, result) => self.handle_diff(key, result),
            Update::DiffActionFailed(key, error) => self.handle_diff_action_failed(key, error),
            Update::DiffAction(tab, undoing, result) => {
                self.handle_diff_action(tab, undoing, result);
            }
            Update::GutterStaged(path, result) => self.handle_gutter_staged(&path, result),
            Update::DirectoryPreview(generation, cwd, path, entries) => {
                self.handle_directory_preview(DirectoryPreviewInput {
                    generation,
                    cwd,
                    path,
                    entries,
                });
            }
            Update::Refresh(generation, context, directories, fallback) => {
                self.handle_refresh(RefreshInput {
                    generation,
                    context,
                    directories,
                    fallback,
                });
            }
            Update::ClipboardPaste(session, text) => self.deliver_clipboard_paste(&session, text),
            Update::WorktreeCreated(state, project, start) => {
                self.handle_worktree_created(*state, project, start);
            }
            Update::RestartFinished(message) => self.handle_restart_finished(&message),
            Update::ServiceStarted(result) => self.handle_service_started(result),
            Update::Error(e) => self.handle_error(e),
            Update::Info(i) => self.info = Some(i),
            Update::Workspace(root, op, result) => self.handle_workspace(&root, op, result),
            Update::GitView(key, view) => self.handle_git_view(&key, view),
            Update::LocalHistory(reply) => self.handle_local_history(reply),
            Update::Fonts(reply) => self.handle_fonts(ctx, reply),
            Update::WorktreeProbe(draft, git) => self.apply_worktree_probe(draft, git),
            Update::WorktreeStats(path, git) => self.worktree_stats.apply(path, git),
            Update::TaskChanges(key, files) => self.apply_task_changes(key, files),
            Update::CommitFiles(hash, files) => {
                self.commit_files.insert(hash, Some(files));
            }
            Update::EditorBlame(path, revision, entries) => {
                self.apply_editor_blame(&path, revision, entries);
            }
            Update::GitBase(path, generation, base, root) => {
                self.apply_git_base(path, generation, (base, root));
            }
            Update::GitBaseFailed(path, generation) => self.git_base_failed(path, generation),
            Update::CreateFailed(tab, error) => self.handle_create_failed(&tab, error),
            Update::WorktreeFailed(draft, error) => self.handle_worktree_failed(draft, error),
            Update::LayoutPrepareFailed(generation) => self.layout_prepare_failed(generation),
            Update::LinePreviews(generation, lines) => {
                self.apply_line_previews(generation, lines);
            }
            Update::Search(id, result) => self.handle_search(id, result),
            Update::NameSearch(id, result) => self.handle_name_search(id, result),
            Update::Favicon(url, bytes) => self.apply_favicon(url, bytes),
        }
    }

    pub(crate) fn migrate_attention(&mut self) {
        if self.preferences_writable
            && !self.preferences.attention_migrated
            && !self.attention_pending
            && self
                .attention_requested
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(5))
        {
            self.attention_requested = Some(Instant::now());
            self.attention_pending = self.jobs.send(Job::MigrateAttention).is_ok();
        }
    }

    /// Moves saved bindings still at an old default once per batch
    /// ([`shortcuts::migrate_moved_defaults`]). A batch's marker is set when
    /// the daemon's bindings need no move, so a lost save retries at the
    /// next launch. The save waits for the older settings migrations and
    /// shares their one-save-per-launch flag. It also skips a launch that
    /// ran the Attention migration: this save copies the last published
    /// settings, so it must not race a save made from a fresh snapshot.
    pub(crate) fn migrate_keymap(&mut self) {
        if !self.preferences_writable {
            return;
        }
        let mut settings = self.state.settings.clone();
        let mut changed = false;
        let batches = [
            (
                shortcuts::CMD_E_MOVES,
                &mut self.preferences.keymap_migrated,
            ),
            (
                shortcuts::RENAME_TERMINAL_MOVES,
                &mut self.preferences.keymap_rename_migrated,
            ),
        ];
        for (moves, done) in batches {
            if *done {
                continue;
            }
            if shortcuts::migrate_moved_defaults(&mut settings.keybindings, moves) {
                changed = true;
            } else {
                *done = true;
            }
        }
        if changed
            && self.preferences.typography_migrated
            && self.preferences.attention_migrated
            && self.attention_requested.is_none()
            && !self.migration_requested
        {
            self.migration_requested = true;
            self.send(Request::Settings(settings));
        }
    }
}
