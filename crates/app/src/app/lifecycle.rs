use super::super::{appearance, ui_control};
use eframe::egui::{self};
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::mpsc::{self},
    time::Instant,
};
use terminator_core::*;

use super::super::*;
impl App {
    pub(crate) fn command_dialog_open(&self) -> bool {
        self.palette.open
            || self.center_is_dialog()
            || self.worktree_remove.is_some()
            || self.git.picker.is_some()
            || self.popups.confirm_open()
    }
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Paths) -> Self {
        let mut app = Self::with_context(&cc.egui_ctx, paths.clone());
        match ui_control::spawn(paths, app.services.clone()) {
            Ok(server) => app.control_server = Some(server),
            Err(error) => app.error.set(format!("GUI control server: {error:#}")),
        }
        #[cfg(feature = "test-support")]
        if std::env::var_os("TERMINATOR_TEST_RESPONSIVENESS").is_some()
            && let Some(socket) = std::env::var_os("TERMINATOR_TEST_STALL_NVIM")
            && let Err(error) = app.services.fixture_stalls(socket.into())
        {
            app.error.set(format!("Fixture stalls: {error:#}"));
        }
        app
    }
    // sarah-allow(large_function): one struct literal naming every App field's initial value, a pure data table
    pub(crate) fn with_context(ctx: &egui::Context, paths: Paths) -> Self {
        appearance::install(ctx);
        let _ = terminator_core::policy::EffectivePolicy::refresh();
        let loaded = UiPreferences::load(&paths.data);
        let preferences_writable = loaded.is_ok();
        let preference_error = loaded
            .as_ref()
            .err()
            .map(|e| format!("UI preferences: {e:#}"));
        let upgrade_error = fs::read_to_string(paths.data.join("service-upgrade-error.txt")).ok();
        let preferences = loaded.unwrap_or_default();
        let (tx, updates) = mpsc::channel();
        let (services, service_owner) =
            gui_services::Services::new(paths.clone(), ctx.clone(), tx.clone()).unwrap_or_else(
                |error| {
                    crate::console::Console::err(format_args!("start GUI services: {error:#}"));
                    crate::install::installation::show_start_failure(&format!(
                        "Start GUI services: {error:#}"
                    ));
                    std::process::exit(1);
                },
            );
        let markdown = markdown::Previews::with_services(ctx, services.clone());
        let jobs = exit::JobQueue::supervised(services.clone());
        let refresh = refresh::spawn_async(services.clone());
        let metadata_jobs = metadata_refresh::spawn(services.clone());
        let ports_jobs = crate::ports_refresh::spawn(services.clone());
        let devices_jobs = crate::devices_refresh::spawn(services.clone(), paths.runtime.clone());
        let quota_jobs = crate::quota_refresh::spawn(services.clone(), paths.data.clone());
        let resource_tx = resource_sample::spawn(tx.clone(), {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        });
        let update_tx = tx.clone();
        let image_jobs = gui_services::ImageJobs(services.clone());
        let _ = jobs.send(Job::HookStatus);
        let (pty_tx, pty_rx) = mpsc::channel();
        // Language servers run as actors on the GUI service supervisor:
        // without this, per-frame sync would spawn Tokio processes from
        // the GUI thread, which owns no runtime and panics.
        let mut lsp = lsp_manager::LspManager::new();
        lsp.set_services(services.clone());
        lsp.set_trust_decisions(&preferences.lsp_trust);
        Self {
            file_activation: None,
            git: super::git_panel_state::GitPanelState::default(),
            explorer_search: Vec::new(),
            explorer_search_error: None,
            explorer_search_generation: 0,
            explorer_search_pending: false,
            explorer_search_last: None,
            explorer_query: String::new(),
            explorer_names: crate::sidebar_ui::NameFilterState::default(),
            name_prompt: None,
            name_prompt_focus: false,
            name_prompt_widget: None,
            pending_delete: Vec::new(),
            explorer_selection: Vec::new(),
            explorer_anchor: None,
            session_selection: crate::sidebar_ui::SessionSelection::default(),
            explorer_clipboard: None,
            explorer_speed: String::new(),
            explorer_speed_at: std::time::Instant::now(),
            explorer_focus_find: false,
            explorer_undo: Vec::new(),
            explorer_undoing: Vec::new(),
            explorer_scroll_to: None,
            explorer_followed: None,
            services: services.clone(),
            service_owner,
            service_completion: None,
            service_ready: std::collections::VecDeque::default(),
            ui_service_peak_ms: 0.0,
            exit: exit::Exit::default(),
            exit_attempt: 0,
            updater: updater::Updater::new(ctx),
            #[cfg(any(not(target_os = "macos"), test))]
            windows_updates: windows_updates::WindowsUpdateCheck::new(),
            #[cfg(all(not(test), any(target_os = "macos", target_os = "linux")))]
            status_waiting_shown: None,
            #[cfg(any(test, target_os = "macos", target_os = "linux"))]
            status_menu_index: None,
            installation_error: None,
            service_op: ServiceOp::Idle,
            service_failure: upgrade_error.clone().map(|message| ServiceFailure {
                task: ServiceTask::Upgrade,
                message,
            }),
            automatic_repair_attempt: None,
            #[cfg(feature = "test-support")]
            diagnostics: diagnostics::Diagnostics::default(),
            preferences_saved: preferences.clone(),
            preferences,
            preferences_writable,
            preferences_pending: false,
            preferences_retry_at: None,
            project_width: 225.0,
            pending_left_width: None,
            migration_requested: false,
            attention_requested: None,
            attention_pending: false,
            selection_generation: 0,
            paths,
            state: State::default(),
            state_loaded: false,
            idle_close_pending: None,
            idle_close_snapshot: Vec::new(),
            idle_close_fallback: None,
            layouts: HashMap::new(),
            layout_readonly: HashSet::new(),
            close_workspace: None,
            close_workspace_queue: Vec::new(),
            workspace_insert: HashMap::new(),
            post_create: PostCreateQueue::default(),
            workspace_visible: None,
            layout_saved: HashMap::new(),
            layout_pending: HashMap::new(),
            layout_signature: None,
            layout_generation: 0,
            selected: None,
            active_session: None,
            last_main_focus: None,
            last_strip_focus: None,
            non_terminal_selected: false,
            images: HashMap::new(),
            browser_host: browser_host::BrowserHost::new(),
            visible_browsers: Vec::new(),
            browser_covers: Vec::new(),
            browser_urls: HashMap::new(),
            favicons: HashMap::new(),
            browser_submit: None,
            browser_extras: Default::default(),
            remote_ui: crate::remote_ui::RemoteUi::default(),
            vnc_fullscreen: None,
            vnc_views: HashMap::new(),
            chat: crate::chat::ChatGui::default(),
            remote_apps: crate::remote_apps_ui::RemoteAppsGui::default(),
            vnc_sidebar: crate::vnc_ui::VncSidebarState::default(),
            visible_vnc: HashSet::new(),
            player: player::Controller::new(services),
            markdown,
            visible_images: HashSet::new(),
            image_generation: 0,
            image_jobs,
            tables: crate::document_view::Tables::default(),
            backends: HashMap::new(),
            visible_sessions: HashSet::new(),
            backend_ids: HashMap::new(),
            next_backend: 0,
            attach_budget: HashMap::new(),
            attach_started: HashMap::new(),
            attach_failed: HashSet::new(),
            attach_error: HashMap::new(),
            pty_tx,
            pty_rx,
            jobs,
            updates,
            update_tx,
            picker: Picker::Idle,
            dock_ops: Default::default(),
            dock_back_targets: Vec::new(),
            pane_ops: Default::default(),
            floating: Vec::new(),
            float_pane_by_tab: HashMap::new(),
            float_pane_tabs: HashMap::new(),
            float_focus: None,
            strip_pane_by_tab: HashMap::new(),
            strip_pane_tabs: HashMap::new(),
            pane_by_tab: HashMap::new(),

            pane_tabs: HashMap::new(),
            pane_index: None,
            native_focus_pending: None,
            pending_layout_save: false,
            drag: super::drag_state::DragState::default(),
            diff_replacement: None,
            terminal_context: HashMap::new(),
            missing_projects: HashSet::new(),
            missing_folder: super::missing_folder::MissingFolder::default(),
            project_names: crate::sidebar_ui::ProjectNames::default(),
            texts: HashMap::new(),
            diffs: HashMap::new(),
            diff_split: HashSet::new(),
            diff_split_ratio: 0.5,
            diff_split_scroll: HashMap::new(),
            diff_preview: HashSet::new(),
            diff_reviews: HashMap::new(),
            diff_notes: Default::default(),
            task_changes: None,
            loading: HashSet::new(),
            git_views: HashMap::new(),
            selected_commit: None,
            dirs: HashMap::new(),
            directory_errors: HashMap::new(),
            context: None,
            metadata: None,
            metadata_jobs,
            metadata_request: None,
            metadata_generation: 0,
            ports_jobs,
            ports: Default::default(),
            devices: crate::sidebar_ui::devices::DevicesTool::new(devices_jobs),
            quota_jobs,
            quota: Default::default(),
            resources: None,
            resource_tx,
            resource_request: None,
            context_path: None,
            error: StatusLine::new(preference_error.or(upgrade_error)),
            info: None,
            dismissed_degraded: None,
            info_since: None,
            center: crate::CenterPage::Workspace,
            settings_session: false,
            settings_pending: None,
            editor_preset: external_editor::CUSTOM,
            settings_draft: Settings::default(),
            settings_section: SettingsSection::Appearance,
            settings_search: String::new(),
            custom_shell: false,
            settings_probes: std::cell::RefCell::default(),
            custom_editor: false,
            shortcut_capture: None,
            palette: super::palette_state::PaletteState::new(),
            switcher: None,
            structure: crate::sidebar_ui::StructureState::default(),
            worktree_draft: None,
            worktree_remove: None,
            worktree_remove_check: Default::default(),
            theme: AppearanceConfig::default(),
            terminal_theme: None,
            theme_committed: AppearanceConfig::default(),
            theme_draft: AppearanceConfig::default(),
            theme_source: String::new(),
            theme_conflict: false,
            fonts: crate::appearance::fonts::FontState::default(),
            hook_status: HashMap::new(),
            hook_feedback: None,
            statusline_installed: None,
            installed_agents: Vec::new(),
            tasks: crate::tasks::TaskState::default(),
            flows: crate::flows::FlowsState::default(),
            swarm: crate::swarm::SwarmState::default(),
            onboarding: crate::onboarding::Onboarding::default(),
            tool_probes: crate::workspace_ui::ToolProbes::default(),
            theme_import: crate::settings_ui::ThemeImport::default(),
            plugins: crate::plugins::PluginsState::default(),
            detail: None,
            close_session: None,
            clear_scrollback: None,
            popups: popup::Popups::default(),
            layout_save_name: None,
            editor_close_sessions: HashSet::new(),
            editor_close_prompts: Vec::new(),
            rename_session: None,
            rename_focus: false,
            rename_surface: RenameSurface::Sidebar,
            rename_seen: false,
            rename_painted: false,
            rename_missed: false,
            rename_field_id: None,
            rename_group: None,
            editor_origins: HashMap::new(),
            search: String::new(),
            scrollback_hits: crate::app::ScrollbackHits::default(),
            commands_filter: String::new(),
            command_blocks: HashMap::new(),
            local_history: None,
            terminal_find: HashMap::new(),
            history_filter: HashMap::new(),
            native_docs: HashMap::new(),
            native_hover_markdown_cache: egui_commonmark::CommonMarkCache::default(),
            native_pending_line: HashMap::new(),
            native_pending_col: HashMap::new(),
            native_prune_wanted: false,
            lsp,
            native_close_prompts: Vec::new(),
            native_close_after_save: Vec::new(),
            pending_app_quit: false,
            vnc_quit_prompt: false,
            vnc_quit_confirmed: false,
            pending_native_close: Vec::new(),
            pending_native_splits: Vec::new(),
            pending_goto: Vec::new(),
            pending_gutter_diffs: Vec::new(),
            usages: None,
            hierarchy: None,
            find_bar: None,
            find_in_files: None,
            completion: None,
            signature: None,
            code_actions: None,
            double_shift: Default::default(),
            resolve_attempts: 0,
            resolve_revision: 0,
            action_apply: None,
            git_bases: HashMap::new(),
            git_base_pending: std::collections::HashSet::new(),
            git_base_generation: 0,
            gutter_popup: None,
            editor_blame: std::collections::HashMap::new(),
            merge: HashMap::new(),
            image_diffs: HashMap::new(),
            commit_files: HashMap::new(),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            native_rename: None,
            file_index: terminator_native_edit::finder::FileIndex::empty(),
            file_index_rx: None,
            file_index_roots: Vec::new(),
            file_index_at: None,
            pending_unavailable_close: Vec::new(),
            unavailable_tab_count: 0,
            pending_git_tabs: None,
            pending_quit_all: None,
            pending_quit_all_after_save: None,
            native_nav: native_editor::NavPending::default(),
            diff_nav: None,
            path_text: String::new(),
            last_save: Instant::now(),
            refresh,
            refresh_request: None,
            refresh_generation: 0,
            visible_dirs: Vec::new(),
            expanded_dirs: HashSet::new(),
            explorer_reveal: None,
            watch_fallback: false,
            targets: HashMap::new(),
            hover_popup: None,
            hover_popup_blocks_input: false,
            key_modes: Default::default(),
            last_heartbeat: Instant::now(),
            repaint_probe: RepaintProbe::enabled(),
            last_focus: None,
            focus_cleared_notice: None,
            highlight_session: None,
            highlight_since: Instant::now(),
            worktree_stats: Default::default(),
            presentations: std::cell::RefCell::default(),
            sidebar_projects: std::cell::RefCell::default(),
            sidebar_cache: std::cell::RefCell::default(),
            unread_selected: None,
            triage: Default::default(),
            connected: false,
            control_server: None,
            git_extras: Default::default(),
            composer: Default::default(),
            scrollback_find: Default::default(),
            agent_sessions: Default::default(),
            transcript: Default::default(),
            broadcast: Default::default(),
            quick_terminal: Default::default(),
            launch: Default::default(),
            phone_pairing: Default::default(),
        }
    }
    pub(crate) fn fixture_rect(&self, ctx: &egui::Context, name: &str) -> Option<[f32; 4]> {
        ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(("fixture-target", name))))
            .map(|r| [r.min.x, r.min.y, r.width(), r.height()])
    }
}
