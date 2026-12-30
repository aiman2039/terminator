use super::super::ui_control;
use anyhow::Result;
use eframe::egui::{self};
use egui_term::{PtyEvent, TerminalBackend};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
    time::Instant,
};
use terminator_core::*;

use super::super::*;
pub struct App {
    pub(crate) file_activation: Option<FileActivation>,
    pub(crate) git: super::git_panel_state::GitPanelState,
    /// Explorer search results (Contents mode) and the query that produced them.
    pub(crate) explorer_search: Vec<search::Hit>,
    pub(crate) explorer_search_error: Option<String>,
    pub(crate) explorer_search_generation: u64,
    pub(crate) explorer_search_pending: bool,
    /// The folder and query of the last Contents search; either changing
    /// runs a new one.
    pub(crate) explorer_search_last: Option<(PathBuf, search::Query)>,
    pub(crate) explorer_query: String,
    /// Names filter walk: the folders that hold a match.
    pub(crate) explorer_names: crate::sidebar_ui::NameFilterState,
    pub(crate) name_prompt: Option<workspace_ops::NamePrompt>,
    /// The name field takes keyboard focus on its next paint, then this clears.
    pub(crate) name_prompt_focus: bool,
    /// Widget ID of the name-prompt field as last painted. The ID is scoped
    /// to the hosting sidebar, so focus handling must use the painted one.
    pub(crate) name_prompt_widget: Option<egui::Id>,
    /// Paths a Move to Trash prompt asks about; empty when none is open.
    /// Each request replaces the whole set, so prompts never mix.
    pub(crate) pending_delete: Vec<PathBuf>,
    /// Explorer tree selection, in click order, plus its range anchor.
    pub(crate) explorer_selection: Vec<PathBuf>,
    pub(crate) explorer_anchor: Option<PathBuf>,
    /// Project sidebar session-row selection and its bulk close queue.
    pub(crate) session_selection: crate::sidebar_ui::SessionSelection,
    /// Explorer file clipboard: paths and whether paste moves them.
    pub(crate) explorer_clipboard: Option<(Vec<PathBuf>, bool)>,
    /// Type-to-search text in the focused tree and when it was last typed.
    pub(crate) explorer_speed: String,
    pub(crate) explorer_speed_at: std::time::Instant,
    /// Focus the Explorer search field on the next paint.
    pub(crate) explorer_focus_find: bool,
    /// Explorer renames and moves, newest last, as `(from, to)` pairs per
    /// action, for Cmd/Ctrl+Z.
    pub(crate) explorer_undo: Vec<Vec<(std::path::PathBuf, std::path::PathBuf)>>,
    /// Renames queued by an undo, so their success is not recorded again.
    pub(crate) explorer_undoing: Vec<(std::path::PathBuf, std::path::PathBuf)>,
    /// Row the tree should scroll into view on its next paint.
    pub(crate) explorer_scroll_to: Option<PathBuf>,
    /// Last file auto-reveal followed, so it reveals once per focus change.
    pub(crate) explorer_followed: Option<PathBuf>,
    pub(crate) services: gui_services::Services,
    pub(crate) service_owner: gui_services::Owner,
    pub(crate) service_completion: Option<async_service::Completion<Vec<Update>>>,
    pub(crate) service_ready: std::collections::VecDeque<Update>,
    pub(crate) ui_service_peak_ms: f64,
    pub(crate) installation_error: Option<String>,
    pub(crate) service_op: ServiceOp,
    pub(crate) service_failure: Option<ServiceFailure>,
    pub(crate) automatic_repair_attempt: Option<String>,
    pub(crate) exit: exit::Exit,
    pub(crate) exit_attempt: u64,
    pub(crate) updater: updater::Updater,
    #[cfg(any(not(target_os = "macos"), test))]
    pub(crate) windows_updates: windows_updates::WindowsUpdateCheck,
    /// Last waiting count painted on the macOS menu-bar icon.
    #[cfg(all(not(test), any(target_os = "macos", target_os = "linux")))]
    pub(crate) status_waiting_shown: Option<usize>,
    /// Sidebar index the macOS status menu was last built from.
    #[cfg(any(test, target_os = "macos", target_os = "linux"))]
    pub(crate) status_menu_index: Option<std::sync::Arc<crate::chrome::sidebar_cache::Index>>,
    #[cfg(feature = "test-support")]
    pub(crate) diagnostics: diagnostics::Diagnostics,
    pub(crate) paths: Paths,
    pub(crate) preferences: UiPreferences,
    pub(crate) preferences_saved: UiPreferences,
    pub(crate) preferences_writable: bool,
    pub(crate) preferences_pending: bool,
    /// After a failed save, the next save waits until this time.
    pub(crate) preferences_retry_at: Option<Instant>,
    pub(crate) project_width: f32,
    /// Left sidebar width a layout preset applies on the next frame.
    pub(crate) pending_left_width: Option<f32>,
    pub(crate) migration_requested: bool,
    pub(crate) attention_requested: Option<Instant>,
    pub(crate) attention_pending: bool,
    pub(crate) selection_generation: u64,
    pub(crate) state: State,
    pub(crate) state_loaded: bool,
    pub(crate) idle_close_pending: Option<editor_close::Target>,
    pub(crate) idle_close_snapshot: Vec<Tab>,
    pub(crate) idle_close_fallback: Option<editor_close::Target>,
    pub(crate) layouts: HashMap<String, Workspace>,
    pub(crate) layout_readonly: HashSet<String>,
    pub(crate) close_workspace: Option<(String, String)>,
    pub(crate) close_workspace_queue: Vec<String>,
    pub(crate) workspace_insert: HashMap<String, usize>,
    pub(crate) post_create: PostCreateQueue,
    pub(crate) workspace_visible: Option<(String, String)>,
    pub(crate) layout_saved: HashMap<String, String>,
    pub(crate) layout_pending: HashMap<String, String>,
    /// Signature of the last layouts sent to the daemon. `save_layouts` skips an unchanged
    /// set: no workspace clone, no thread crossing, no GUI wake every second.
    pub(crate) layout_signature: Option<Vec<(String, u64)>>,
    pub(crate) layout_generation: u64,
    pub(crate) selected: Option<String>,
    pub(crate) active_session: Option<String>,
    /// Focused tabs `sync_active_session` last saw. Sync only follows focus
    /// *moves* in either dock so clicking the other dock is never clobbered.
    /// Strip moves are recorded while the strip is hidden and applied only
    /// while it is on screen, so revealing it does not replay a stale move.
    /// A move in both docks on the same call is a project switch: the main
    /// pane wins, and the strip focus is only recorded.
    pub(crate) last_main_focus: Option<Tab>,
    pub(crate) last_strip_focus: Option<Tab>,
    /// Set when focus lands on an image, browser, diff, player, or editor.
    /// Closing the active terminal clears it so recovery can run.
    pub(crate) non_terminal_selected: bool,
    pub(crate) images: HashMap<PathBuf, image_preview::Preview>,
    pub(crate) browser_host: browser_host::BrowserHost,
    pub(crate) visible_browsers: Vec<browser_host::VisibleBrowser>,
    /// This frame's popup and menu rects that hide a native browser view,
    /// each with its window. See [`Self::note_browser_covers`].
    pub(crate) browser_covers: Vec<(egui::ViewportId, egui::Rect)>,
    pub(crate) browser_urls: HashMap<String, String>,
    /// Browser tab icons by icon URL; never evicted (one entry per site).
    pub(crate) favicons: HashMap<String, crate::browser::favicon::Favicon>,
    pub(crate) browser_submit: Option<(String, BrowserTarget)>,
    /// Find bars and the closed Browser tab stack.
    pub(crate) browser_extras: crate::browser::extras::BrowserExtras,
    pub(crate) remote_ui: crate::remote_ui::RemoteUi,
    pub(crate) vnc_fullscreen: Option<Tab>,
    pub(crate) vnc_views: HashMap<String, crate::vnc_ui::VncViewState>,
    pub(crate) vnc_sidebar: crate::vnc_ui::VncSidebarState,
    pub(crate) visible_vnc: HashSet<String>,
    /// Remote app windows (`remote-apps-v1`): sessions by project and
    /// textures by window.
    pub(crate) chat: crate::chat::ChatGui,
    pub(crate) remote_apps: crate::remote_apps_ui::RemoteAppsGui,
    pub(crate) player: player::Controller,
    pub(crate) markdown: markdown::Previews,
    pub(crate) visible_images: HashSet<PathBuf>,
    pub(crate) image_generation: u64,
    pub(crate) image_jobs: gui_services::ImageJobs,
    /// CSV/TSV tables of `Tab::Document` panes painted this frame.
    pub(crate) tables: crate::document_view::Tables,
    pub(crate) backends: HashMap<String, TerminalBackend>,
    pub(crate) visible_sessions: HashSet<String>,
    pub(crate) backend_ids: HashMap<u64, String>,
    pub(crate) next_backend: u64,
    /// Failed attaches for a session, keyed by its working directory.
    pub(crate) attach_budget: HashMap<String, retry_budget::AttachmentRetry>,
    pub(crate) attach_started: HashMap<String, Instant>,
    pub(crate) attach_failed: HashSet<u64>,
    pub(crate) attach_error: HashMap<String, String>,
    pub(crate) pty_tx: Sender<(u64, PtyEvent)>,
    pub(crate) pty_rx: Receiver<(u64, PtyEvent)>,
    pub(crate) jobs: exit::JobQueue,
    pub(crate) updates: Receiver<Update>,
    pub(crate) update_tx: Sender<Update>,
    /// The one native file picker: requested, open, or idle.
    pub(crate) picker: Picker,
    /// Tab creation, focus, and pane moves asked for while their dock is
    /// checked out for paint, applied in order once it is checked back in.
    pub(crate) dock_ops: super::docking::DockOps,
    /// Sibling top-level tabs as (id, label, icon), snapshotted by the
    /// workspace strip before the main dock paints so the pane menu can
    /// offer dock-back targets while the workspace is checked out.
    /// Excludes the active tab.
    pub(crate) dock_back_targets: Vec<(String, String, &'static str)>,
    pub(crate) pane_ops: super::docking::PaneOps,
    /// Docks detached into their own OS windows, rendered every frame by
    /// [`Self::paint_floating`]. Closing a window docks its layout back.
    pub(crate) floating: Vec<FloatingWindow>,
    /// Floating-dock pane lookup, rebuilt every floating render (small
    /// docks; no cache). Reads the window under render only.
    pub(crate) float_pane_by_tab: HashMap<String, egui_dock::NodePath>,
    pub(crate) float_pane_tabs: HashMap<egui_dock::NodePath, Vec<Tab>>,
    /// The focused tab of the floating window under render, if any.
    pub(crate) float_focus: Option<Tab>,
    /// Strip-dock pane lookup, rebuilt every strip render (the main-dock
    /// maps only ever cover the main dock; paths are meaningless across
    /// docks).
    pub(crate) strip_pane_by_tab: HashMap<String, egui_dock::NodePath>,
    pub(crate) strip_pane_tabs: HashMap<egui_dock::NodePath, Vec<Tab>>,
    pub(crate) pane_by_tab: HashMap<String, egui_dock::NodePath>,
    pub(crate) pane_tabs: HashMap<egui_dock::NodePath, Vec<Tab>>,
    pub(crate) pane_index: Option<PaneIndex>,
    pub(crate) native_focus_pending: Option<PaneSource>,
    /// A cross-dock move changed a dock that was checked out for paint.
    /// Baselines and layout save run after that dock is inserted again.
    pub(crate) pending_layout_save: bool,
    pub(crate) drag: super::drag_state::DragState,
    /// Diff navigation requested while its dock is checked out for painting.
    pub(crate) diff_replacement: Option<(Tab, Tab)>,
    pub(crate) terminal_context: HashMap<String, String>,
    pub(crate) missing_projects: HashSet<String>,
    pub(crate) missing_folder: super::missing_folder::MissingFolder,
    /// Daemon project names and the sidebar rename draft.
    pub(crate) project_names: crate::sidebar_ui::ProjectNames,
    pub(crate) texts: HashMap<String, String>,
    pub(crate) diffs: HashMap<String, Result<std::sync::Arc<diff::DiffDocument>, String>>,
    pub(crate) diff_split: HashSet<String>,
    pub(crate) diff_split_ratio: f32,
    pub(crate) diff_split_scroll: HashMap<String, f32>,
    pub(crate) diff_preview: HashSet<String>,
    pub(crate) diff_reviews: HashMap<String, diff::review::State>,
    /// Diff review notes waiting to go to an agent (GUI-only).
    pub(crate) diff_notes: diff::notes::Notes,
    /// Data of `CenterPage::TaskChanges`.
    pub(crate) task_changes: Option<crate::task_changes::TaskChanges>,
    pub(crate) loading: HashSet<String>,
    /// Commit-log and blame tab contents, loaded by `Job::GitView`.
    pub(crate) git_views: HashMap<String, crate::GitView>,
    pub(crate) selected_commit: Option<String>,
    pub(crate) dirs: HashMap<PathBuf, Vec<terminator_git::Entry>>,
    pub(crate) directory_errors: HashMap<PathBuf, services::DirectoryError>,
    pub(crate) context: Option<services::ContextData>,
    pub(crate) metadata: Option<metadata::Metadata>,
    pub(crate) metadata_jobs: tokio::sync::watch::Sender<Option<metadata_refresh::Request>>,
    pub(crate) metadata_request: Option<metadata_refresh::Request>,
    pub(crate) metadata_generation: u64,
    pub(crate) ports_jobs: crate::ports_refresh::PortsJobs,
    pub(crate) ports: crate::sidebar_ui::ports::PortsTool,
    pub(crate) devices: crate::sidebar_ui::devices::DevicesTool,
    pub(crate) quota_jobs: crate::quota_refresh::QuotaJobs,
    pub(crate) quota: crate::sidebar_ui::usage::UsageTool,
    pub(crate) resources: Option<resource_sample::Sample>,
    pub(crate) resource_tx: std::sync::mpsc::Sender<Option<resource_sample::Request>>,
    pub(crate) resource_request: Option<resource_sample::Request>,
    pub(crate) context_path: Option<PathBuf>,
    /// Status-bar error with its kind and dismiss state.
    pub(crate) error: StatusLine,
    pub(crate) info: Option<String>,
    /// The session service health note the user dismissed (GUI memory
    /// only). See [`Self::degraded_note`].
    pub(crate) dismissed_degraded: Option<String>,
    /// The info text on screen and when it appeared: it clears after a while.
    pub(crate) info_since: Option<(String, std::time::Instant)>,
    /// The page in the main pane; written only by `show_center`.
    pub(crate) center: crate::CenterPage,
    pub(crate) settings_session: bool,
    pub(crate) settings_pending: Option<settings_ui::SettingsPending>,
    pub(crate) editor_preset: usize,
    pub(crate) settings_draft: Settings,
    pub(crate) settings_section: SettingsSection,
    pub(crate) settings_search: String,
    pub(crate) custom_shell: bool,
    /// Settings-session cache of PATH probes so the Settings page does not
    /// walk PATH on every repaint. Cleared when a session begins.
    pub(crate) settings_probes: std::cell::RefCell<settings_ui::Probes>,
    pub(crate) custom_editor: bool,
    pub(crate) shortcut_capture: Option<String>,
    pub(crate) palette: super::palette_state::PaletteState,
    /// Open Ctrl+Tab recent-tab switcher, if any.
    pub(crate) switcher: Option<crate::chrome::switcher::Switcher>,
    pub(crate) structure: crate::sidebar_ui::StructureState,
    /// The new-worktree form; kept only on the worktree center pages.
    pub(crate) worktree_draft: Option<worktree_ui::WorktreeDraft>,
    pub(crate) worktree_remove: Option<String>,
    /// The Remove worktree dialog's read-only Git check.
    pub(crate) worktree_remove_check: crate::chrome::dialogs_ui::RemoveCheck,
    pub(crate) theme: AppearanceConfig,
    pub(crate) terminal_theme: Option<(String, String, egui_term::TerminalTheme)>,
    pub(crate) theme_committed: AppearanceConfig,
    pub(crate) theme_draft: AppearanceConfig,
    pub(crate) theme_source: String,
    pub(crate) theme_conflict: bool,
    /// System terminal and CJK font choices.
    pub(crate) fonts: crate::appearance::fonts::FontState,
    pub(crate) hook_status: HashMap<String, bool>,
    pub(crate) hook_feedback: Option<String>,
    /// The Claude Code status-line usage source is installed.
    pub(crate) statusline_installed: Option<bool>,
    /// Catalog agents on PATH, for the agent launchers.
    pub(crate) installed_agents: Vec<crate::agent_launch::InstalledAgent>,
    /// Run task window and the last task run.
    pub(crate) tasks: crate::tasks::TaskState,
    /// The Run flow window and the Flows tool window.
    pub(crate) flows: crate::flows::FlowsState,
    /// Agent Swarm Board workspace tab state.
    pub(crate) swarm: crate::swarm::SwarmState,
    /// Welcome and What's New pages.
    pub(crate) onboarding: crate::onboarding::Onboarding,
    /// Start panel PATH probes (Neovim, Git).
    pub(crate) tool_probes: crate::workspace_ui::ToolProbes,
    /// Settings → Appearance theme file import.
    pub(crate) theme_import: crate::settings_ui::ThemeImport,
    /// Installed data-only plugins and the Settings → Plugins jobs.
    pub(crate) plugins: crate::plugins::PluginsState,
    pub(crate) detail: Option<String>,
    pub(crate) close_session: Option<String>,
    /// Session of the open "Clear saved scrollback" confirmation.
    pub(crate) clear_scrollback: Option<String>,
    pub(crate) popups: popup::Popups,
    /// Dialog shown when user picks "Save layout" from the palette.
    /// `Some(name)` = dialog open with pre-filled name.
    pub(crate) layout_save_name: Option<String>,
    pub(crate) editor_close_sessions: HashSet<String>,
    pub(crate) editor_close_prompts: Vec<(editor_close::Target, Vec<String>, String)>,
    pub(crate) rename_session: Option<(String, String)>,
    pub(crate) rename_focus: bool,
    pub(crate) rename_surface: RenameSurface,
    /// The menu starts a rename after that row's field slot, so the first
    /// frame has no field. This skips the "field was not drawn" check once.
    pub(crate) rename_seen: bool,
    /// `inline_rename` painted during this frame.
    pub(crate) rename_painted: bool,
    /// The field was expected and was not drawn. Terminals stay live until it
    /// paints again.
    pub(crate) rename_missed: bool,
    /// Last painted rename field, so a hidden field can drop keyboard focus.
    pub(crate) rename_field_id: Option<egui::Id>,
    /// Sidebar tab group rename in progress.
    pub(crate) rename_group: Option<super::inline_rename::GroupRename>,
    pub(crate) editor_origins: HashMap<String, Vec<Tab>>,
    pub(crate) search: String,
    pub(crate) scrollback_hits: crate::app::ScrollbackHits,
    /// Commands page filter; separate from the scrollback query (#201).
    pub(crate) commands_filter: String,
    /// Shared so the Commands page borrows them without a per-frame clone.
    pub(crate) command_blocks:
        HashMap<String, std::sync::Arc<[terminator_core::command_blocks::CommandBlock]>>,
    /// Data of `CenterPage::LocalHistory`.
    pub(crate) local_history: Option<crate::local_history::Page>,
    pub(crate) terminal_find: HashMap<String, TerminalFind>,
    pub(crate) history_filter: HashMap<String, String>,
    pub(crate) native_docs: HashMap<PathBuf, native_editor::NativeDoc>,
    pub(crate) native_hover_markdown_cache: egui_commonmark::CommonMarkCache,
    pub(crate) native_pending_line: HashMap<PathBuf, usize>,
    /// LSP (UTF-16) column for a pending jump, converted against the loaded
    /// line so the GUI thread never reads the target file itself.
    pub(crate) native_pending_col: HashMap<PathBuf, u32>,
    /// A pane closed a clean native tab: prune buffers once the dock is
    /// checked back in.
    pub(crate) native_prune_wanted: bool,
    pub(crate) lsp: lsp_manager::LspManager,
    /// Dirty-editor close prompts, oldest first, each with the flow that
    /// asked (pane, quit, workspace close) and the issuing view, if any.
    pub(crate) native_close_prompts: Vec<native_editor::NativeCloseRequest>,
    /// Save-then-close requests (`:wq`, Save and close) waiting on their
    /// save, with owner and issuing view (captured when the save starts).
    pub(crate) native_close_after_save: Vec<native_editor::NativeCloseRequest>,
    /// Quit is waiting on the unsaved-native prompt. Save or discard continues it.
    pub(crate) pending_app_quit: bool,
    /// Quit is waiting on "VNC sessions stay connected"; and whether that
    /// was answered for this quit.
    pub(crate) vnc_quit_prompt: bool,
    pub(crate) vnc_quit_confirmed: bool,
    /// Deferred native closes: path, force flag, and the issuing view.
    /// `:q!` takes every view; a plain close removes only its issuing
    /// view, preserving other copies of the same file.
    pub(crate) pending_native_close: Vec<(PathBuf, bool, Option<native_editor::CloseIssuer>)>,
    pub(crate) pending_native_splits: Vec<(egui::ViewportId, PathBuf, native_editor::NativeSplit)>,
    /// Finished cross-file goto jumps waiting for the workspace to be
    /// checked back in: the file view renders while its workspace is
    /// checked out, so looking up the originating project there always
    /// misses and drops the jump.
    pub(crate) pending_goto: Vec<lsp_manager::GotoJump>,
    /// Gutter "Show diff" files, opened once the workspace is checked in.
    pub(crate) pending_gutter_diffs: Vec<PathBuf>,
    /// Read-only reference list for the native editor.
    /// Find Usages / declaration chooser window.
    pub(crate) usages: Option<crate::native_editor::UsagesView>,
    /// The call / type hierarchy window.
    pub(crate) hierarchy: Option<crate::native_editor::HierarchyView>,
    /// Find/replace bar of one native editor.
    pub(crate) find_bar: Option<crate::native_editor::FindBar>,
    /// The Find in Files window and its search in flight.
    pub(crate) find_in_files: Option<crate::native_editor::FindInFiles>,
    /// Completion popup of one native editor.
    pub(crate) completion: Option<crate::native_editor::CompletionPopup>,
    /// Parameter info of one native editor.
    pub(crate) signature: Option<crate::native_editor::SignaturePopup>,
    /// Alt+Enter code actions of one native editor.
    pub(crate) code_actions: Option<crate::native_editor::ActionsPopup>,
    /// Double-Shift detector for the `JetBrains` keymap.
    pub(crate) double_shift: crate::chrome::shortcuts::DoubleShift,
    /// Re-sent `codeAction/resolve` requests for the picked action.
    pub(crate) resolve_attempts: u8,
    /// Buffer revision the resolved action must still match.
    pub(crate) resolve_revision: u64,
    /// On-disk part of a code action touching files that are not open.
    /// Its open-buffer edits wait until the disk part succeeds.
    pub(crate) action_apply: Option<crate::native_editor::ActionApply>,
    /// `HEAD` text and repository root per open file for gutter markers,
    /// tagged with the Git refresh generation they were read at.
    pub(crate) git_bases: crate::native_editor::GitBases,
    pub(crate) git_base_pending: std::collections::HashSet<PathBuf>,
    pub(crate) git_base_generation: u64,
    pub(crate) gutter_popup: Option<crate::native_editor::GutterPopup>,
    /// Files showing blame in the gutter, with their annotations.
    pub(crate) editor_blame: std::collections::HashMap<PathBuf, crate::native_editor::EditorBlame>,
    /// Three-way merge tabs by tab key.
    pub(crate) merge: crate::merge::MergeTabs,
    /// Binary image comparisons by diff tab key.
    pub(crate) image_diffs: std::collections::HashMap<String, crate::workspace_ui::ImageDiff>,
    /// Changed files per commit hash (`None` while loading).
    pub(crate) commit_files: HashMap<String, Option<CommitFiles>>,
    /// Jump history for Back/Forward.
    pub(crate) nav_back: Vec<crate::native_editor::NavLocation>,
    pub(crate) nav_forward: Vec<crate::native_editor::NavLocation>,
    pub(crate) native_rename: Option<native_editor::RenameDialog>,
    pub(crate) file_index: terminator_native_edit::finder::FileIndex,
    pub(crate) file_index_rx:
        Option<std::sync::mpsc::Receiver<terminator_native_edit::finder::FileIndex>>,
    pub(crate) file_index_roots: Vec<PathBuf>,
    pub(crate) file_index_at: Option<std::time::Instant>,
    pub(crate) pending_unavailable_close: Vec<String>,
    /// Remaining missing tabs after this frame's automatic cleanup.
    pub(crate) unavailable_tab_count: usize,
    /// `Some` while the main dock paints (out of `layouts`): Git view tabs
    /// opened from a pane wait here until check-in.
    pub(crate) pending_git_tabs: Option<Vec<Tab>>,
    pub(crate) pending_quit_all: Option<bool>,
    /// `:wqa`: quit all once the save-all started with it settles.
    pub(crate) pending_quit_all_after_save: Option<bool>,
    /// Vim navigation from native editors, run after check-in.
    pub(crate) native_nav: native_editor::NavPending,
    /// A diff navigation shortcut or palette command for the active diff
    /// tab, applied when that tab paints next, with the pass it was set in.
    pub(crate) diff_nav: Option<(Action, u64)>,
    pub(crate) path_text: String,
    pub(crate) last_save: Instant,
    pub(crate) refresh: tokio::sync::watch::Sender<Option<refresh::Request>>,
    pub(crate) refresh_request: Option<refresh::Request>,
    pub(crate) refresh_generation: u64,
    pub(crate) visible_dirs: Vec<PathBuf>,
    pub(crate) expanded_dirs: HashSet<PathBuf>,
    /// One Explorer pane's request to open and scroll to its focused file.
    pub(crate) explorer_reveal: Option<sidebar_ui::ExplorerReveal>,
    pub(crate) watch_fallback: bool,
    pub(crate) targets: HashMap<String, Option<services::Target>>,
    pub(crate) hover_popup: Option<HoverPopup>,
    pub(crate) hover_popup_blocks_input: bool,
    /// Terminal hints and copy mode (keys never reach the PTY).
    pub(crate) key_modes: crate::workspace_ui::KeyModes,
    pub(crate) last_heartbeat: Instant,
    /// Env-gated (`TERMINATOR_REPAINT_LOG`) idle-CPU probe. `None` unless the
    /// variable is set, so release builds pay nothing for it.
    pub(crate) repaint_probe: Option<RepaintProbe>,
    pub(crate) last_focus: Option<String>,
    /// Newest notice of the focused terminal that a repeat `Focus` was sent
    /// for, so a notice that arrives on the focused terminal is cleared once.
    pub(crate) focus_cleared_notice: Option<String>,
    pub(crate) highlight_session: Option<String>,
    pub(crate) highlight_since: Instant,
    /// Branch and diff stats of worktree rows, from read-only Git jobs.
    pub(crate) worktree_stats: crate::worktree_stats::WorktreeStats,
    /// Shared render data, invalidated by snapshots and local notice changes.
    pub(crate) presentations: std::cell::RefCell<agent_presence::PresentationCache>,
    pub(crate) sidebar_projects: std::cell::RefCell<HashMap<String, std::sync::Arc<Project>>>,
    pub(crate) sidebar_cache: std::cell::RefCell<sidebar_cache::Cache>,
    /// Unread-view row retained after marking read, until selection/filter changes.
    pub(crate) unread_selected: Option<String>,
    /// Inbox triage: session peek, last undoable action, restores in flight.
    pub(crate) triage: sidebar_ui::Triage,
    pub(crate) connected: bool,
    pub(crate) control_server: Option<ui_control::Server>,
    /// Git preview tab, branch and sync actions, and the pull request panel.
    pub(crate) git_extras: crate::git::GitExtras,
    /// Prompt composer window and follow-up queues (GUI memory).
    pub(crate) composer: crate::composer::ComposerState,
    /// Data of `CenterPage::ScrollbackFind`.
    pub(crate) scrollback_find: crate::scrollback_find::FindPage,
    /// Agent sessions window: past CLI conversations of a project (#314).
    pub(crate) agent_sessions: crate::agent_sessions::AgentSessions,
    /// Transcript window of one agent terminal (GUI memory only).
    pub(crate) transcript: crate::transcript::TranscriptView,
    /// Broadcast input of one workspace tab (GUI memory only).
    pub(crate) broadcast: crate::workspace_ui::Broadcast,
    /// The system-wide quick terminal hotkey and its scratch terminal.
    pub(crate) quick_terminal: crate::workspace_ui::QuickTerminal,
    /// Launch layout window, file reads and saves, and a launch in progress.
    pub(crate) launch: crate::workspace::launch::LaunchState,
    /// Phone page pairing code and devices (`remote-reply-v1`), GUI memory.
    pub(crate) phone_pairing: crate::settings_ui::PhonePairing,
}

pub(crate) fn observation_is_stale(current: &State, incoming: &State) -> bool {
    incoming.client_observation != 0
        && current.client_observation > incoming.client_observation
        && incoming.catalog_revision <= current.catalog_revision
        && (incoming.generation != current.generation || incoming.revision <= current.revision)
}

pub(crate) fn inventory_is_stale(current: &State, incoming: &State) -> bool {
    incoming.catalog_revision < current.catalog_revision
        || (incoming.generation == current.generation && incoming.revision < current.revision)
}

/// A commit's changed files: `(status letter, path)`, or the error.
pub(crate) type CommitFiles = Result<Vec<(char, PathBuf)>, String>;
