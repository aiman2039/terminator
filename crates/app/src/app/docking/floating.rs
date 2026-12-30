//! Floating pane windows: floating a pane out, painting each window's
//! dock in its own viewport, and docking layouts back when they close.

use super::super::center::PaintFloatDockInput;
use super::DockOp;
use crate::*;

impl App {
    /// Panes allowed outside the app window. The player is a global
    /// singleton view; everything else renders in any viewport. A Browser
    /// tab gets a new native view in the window it moves to, so its page
    /// loads again there.
    pub(crate) fn floatable(tab: &Tab) -> bool {
        !matches!(tab, Tab::Player)
    }

    /// Every tab of the floating windows, each with its home project.
    pub(crate) fn floating_tabs(&self) -> impl Iterator<Item = (&String, &Tab)> {
        self.floating.iter().flat_map(|window| {
            window
                .dock
                .iter()
                .flat_map(|dock| dock.iter_all_tabs())
                .map(|(_, tab)| (&window.home.0, tab))
        })
    }

    /// Every open tab with its project: the workspace layouts, then the
    /// floating windows.
    pub(crate) fn open_tabs(&self) -> impl Iterator<Item = (&String, &Tab)> {
        self.layouts
            .iter()
            .flat_map(|(project, workspace)| {
                workspace
                    .tabs
                    .iter()
                    .flat_map(|group| group.layout.iter_all_tabs())
                    .map(move |(_, tab)| (project, tab))
            })
            .chain(self.floating_tabs())
    }

    /// Float the queued pane into its own OS window with a dock holding
    /// just that pane. Runs after the workspace dock is checked back in;
    /// panes that left the dock or cannot float are a silent no-op.
    pub(crate) fn apply_float_pane(
        &mut self,
        project: &str,
        dock: &mut Workspace,
        (pane, source): (Tab, Option<PaneSource>),
    ) {
        if !Self::floatable(&pane) {
            return;
        }
        let home = if let Some(source) = source {
            (source.project == project)
                .then(|| dock.take_view(&source, &pane))
                .flatten()
        } else {
            dock.take_pane(&pane)
        };
        let Some(home) = home else {
            return;
        };
        let viewport = egui::ViewportId::from_hash_of(terminator_core::id());
        self.floating.push(FloatingWindow {
            viewport,
            dock: Some(egui_dock::DockState::new(vec![pane])),
            home: (project.to_owned(), home),
        });
        self.pane_index = None;
        self.pending_layout_save = true;
    }

    /// Returns one floating window's layout to its workspace: a lone pane
    /// rejoins its home leaf exactly like before, while a split layout is
    /// adopted whole as a new top-level tab so its structure survives.
    pub(crate) fn dock_back_window(
        &mut self,
        project: String,
        home: String,
        dock: egui_dock::DockState<Tab>,
    ) {
        let workspace = self.layouts.entry(project).or_insert_with(Workspace::empty);
        let mut tabs = dock
            .iter_all_tabs()
            .map(|(_, tab)| tab.clone())
            .collect::<Vec<_>>();
        if tabs.len() == 1 {
            // Length checked above; the pop cannot miss.
            if let Some(tab) = tabs.pop() {
                workspace.dock_back(tab, &home);
            }
        } else if !tabs.is_empty() {
            workspace.adopt_dock(dock, true);
        }
        self.pane_index = None;
        self.pending_layout_save = true;
    }

    /// Returns every floating window to its workspace, e.g. before the
    /// exit checkpoint so the saved layout stays complete.
    pub(crate) fn dock_back_all_floating(&mut self) {
        for window in std::mem::take(&mut self.floating) {
            if let (Some(dock), (project, home)) = (window.dock, window.home) {
                self.dock_back_window(project, home, dock);
            }
        }
    }

    /// Live window title for a floating pane, mirroring the tab captions.
    pub(crate) fn floating_title(&self, tab: &Tab) -> String {
        match tab {
            Tab::Terminal(sid) => {
                let label = self
                    .state
                    .sessions
                    .iter()
                    .find(|s| s.id == *sid)
                    .map(|s| s.label.clone())
                    .unwrap_or_else(|| "Terminal".into());
                let presented = self.present_session(sid);
                if presented.attention.waiting() > 0 {
                    format!("● {label}")
                } else if presented.attention.failed > 0 {
                    format!("▲ {label}")
                } else {
                    label
                }
            }
            Tab::NativeEditor { path } => format!(
                "{}{}",
                path.file_name().unwrap_or_default().to_string_lossy(),
                if self.native_dirty(path) { " ●" } else { "" }
            ),
            Tab::Image { path } | Tab::Document { path, .. } => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Tab::Diff { path, staged, .. } => format!(
                "{} {}",
                if *staged { "Staged:" } else { "Diff:" },
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Tab::CommitLog { .. } => "Commit Log".into(),
            Tab::Blame { path, .. } => format!(
                "Blame {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Tab::RevisionDiff { .. }
            | Tab::FileHistory { .. }
            | Tab::Merge { .. }
            | Tab::ChangesDiff { .. } => tab.git_title(),
            Tab::Vnc {
                label, host, port, ..
            } => {
                if !label.trim().is_empty() {
                    label.clone()
                } else if !host.trim().is_empty() {
                    format!("{host}:{port}")
                } else {
                    "VNC Viewer".into()
                }
            }
            Tab::RemoteApp { title, .. } => crate::remote_apps_ui::tab_title(title),
            Tab::Chat { id, title, .. } => self.chat_title(id, title),
            Tab::Browser { id, target } => self.browser_title(id, target),
            Tab::Player => "Terminator".into(),
        }
    }

    /// Marks floated panes visible before the end-of-frame prunes. Floats
    /// paint after [`Self::paint_floating`], so without this their backends,
    /// images, and markdown previews would be dropped and re-attached every
    /// frame. Tested by `floated_panes_seed_visibility_before_prune`.
    pub(crate) fn seed_floating_visibility(&mut self) {
        for window in &self.floating {
            let Some(dock) = window.dock.as_ref() else {
                continue;
            };
            for (_, tab) in dock.iter_all_tabs() {
                match tab {
                    Tab::Terminal(sid) => {
                        self.visible_sessions.insert(sid.clone());
                        if self
                            .state
                            .sessions
                            .iter()
                            .find(|session| &session.id == sid)
                            .is_some_and(markdown::available)
                        {
                            self.markdown.retain(sid);
                        }
                    }
                    Tab::Image { path } => {
                        self.visible_images.insert(path.clone());
                    }
                    Tab::Document {
                        path,
                        kind: crate::document_view::DocumentKind::Flow,
                    } => self.flows.mark_visible(path),
                    // The Agent track and Swarm board have no file to keep loaded.
                    Tab::Document {
                        kind:
                            crate::document_view::DocumentKind::Track
                            | crate::document_view::DocumentKind::Run
                            | crate::document_view::DocumentKind::Swarm,
                        ..
                    } => {}
                    Tab::Document { path, .. } => self.tables.mark_visible(path),
                    _ => {}
                }
            }
        }
    }

    /// Renders every floating window's dock in its own OS window. A closed
    /// window docks its whole layout back; an emptied one goes away.
    pub(crate) fn paint_floating(&mut self, ctx: &egui::Context) {
        if self.floating.is_empty() {
            return;
        }
        // Docks are checked out while viewports render so the viewer can
        // borrow the app; windows that stay open move back afterwards.
        let mut closed: Vec<(String, String, egui_dock::DockState<Tab>)> = Vec::new();
        let mut keep: Vec<FloatingWindow> = Vec::with_capacity(self.floating.len());
        for mut window in std::mem::take(&mut self.floating) {
            let Some(mut dock) = window.dock.take() else {
                keep.push(window);
                continue;
            };
            if dock.iter_all_tabs().next().is_none() {
                continue;
            }
            let viewport = window.viewport;
            let project = window.home.0.clone();
            let title = self.floating_title_for_dock(&mut dock);
            let mut close = false;
            let mut returns = Vec::new();
            ctx.show_viewport_immediate(
                viewport,
                egui::ViewportBuilder::default()
                    .with_title(title)
                    .with_inner_size([960.0, 600.0])
                    .with_min_inner_size([420.0, 300.0]),
                |ui, _| {
                    close = ui.ctx().input(|i| i.viewport().close_requested());
                    // Fixture driver for window-close dock-back: the file's
                    // presence closes every float through the same path as
                    // the OS close button. Inert unless the env var is set.
                    #[cfg(feature = "test-support")]
                    if std::env::var_os("TERMINATOR_TEST_CLOSE_FLOATING")
                        .is_some_and(|path| std::path::Path::new(&path).exists())
                    {
                        close = true;
                    }
                    close |= Self::float_dock_back_bar(ui);
                    returns = self.paint_float_dock(PaintFloatDockInput {
                        ui,
                        viewport,
                        project: &project,
                        dock: &mut dock,
                    });
                    self.note_browser_covers(ui.ctx());
                },
            );
            let (all, panes) = Self::take_dock_back(returns, &mut dock);
            for pane in panes {
                let home = window.home.clone();
                closed.push((home.0, home.1, egui_dock::DockState::new(vec![pane])));
            }
            if close || all {
                closed.push((window.home.0, window.home.1, dock));
            } else if dock.iter_all_tabs().next().is_some() {
                window.dock = Some(dock);
                keep.push(window);
            }
            // An emptied window drops its dock and goes away with it.
        }
        self.floating = keep;
        self.follow_preview_replacement();
        self.apply_diff_replacement();
        for (project, home, dock) in closed {
            self.dock_back_window(project, home, dock);
        }
        // Ops of windows that closed without rendering are dead.
        self.prune_dock_ops();
    }

    /// The floating window's top row: Dock back, right-aligned. True when
    /// clicked; it docks the whole window back, like closing it.
    fn float_dock_back_bar(ui: &mut egui::Ui) -> bool {
        let response = appearance::footer_row(ui, |ui| {
            appearance::sidebar_action(
                ui,
                "ArrowDownToLine",
                "Dock back to main window (closing this window also docks its panes back)",
            )
        });
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "float-dock-back", response.rect);
        response.clicked()
    }

    /// Dock-backs asked from this window's pane menu, in order. Returns
    /// whether the whole window goes back, and the panes that left its dock
    /// to go back alone (the window stays for the others).
    fn take_dock_back(
        returns: Vec<DockOp>,
        dock: &mut egui_dock::DockState<Tab>,
    ) -> (bool, Vec<Tab>) {
        let mut panes = Vec::new();
        for op in returns {
            let DockOp::FloatReturn { pane, .. } = op else {
                continue;
            };
            let Some(tab) = pane else {
                return (true, panes);
            };
            match dock.find_tab(&tab) {
                Some(path) if dock.iter_all_tabs().count() > 1 => {
                    let _ = dock.remove_tab(path);
                    panes.push(tab);
                }
                Some(_) => return (true, panes),
                None => {}
            }
        }
        (false, panes)
    }

    /// Live window title for a floating dock, mirroring the tab captions.
    fn floating_title_for_dock(&self, dock: &mut egui_dock::DockState<Tab>) -> String {
        dock.main_surface_mut()
            .find_active_focused()
            .map(|(_, tab)| self.floating_title(tab))
            .unwrap_or_else(|| "Terminator".into())
    }
}
