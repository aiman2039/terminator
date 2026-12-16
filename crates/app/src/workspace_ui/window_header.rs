use super::super::*;
#[cfg(not(target_os = "macos"))]
use super::header::paint_window_controls;
use super::header::{
    HEADER_ACTIONS, HEADER_GAP, HeaderAction, HeaderToolBounds, PROJECT_HEADER_GAP,
    PROJECT_HEADER_SLOT, ProjectHeaderChrome, header_action_view, header_tool_bounds,
    header_visible_count, project_header_chrome, project_title_width,
};
/// Narrower than this, the center toolbar and its project switcher are hidden.
const TOOLBAR_MIN_WIDTH: f32 = 120.0;
const SEARCH_LABEL: &str = "Search everywhere";
/// The header search field is at least this wide; narrower, it is an icon.
const SEARCH_FIELD_MIN: f32 = 220.0;
/// Least drag space kept between the branch and the search field.
const SEARCH_FIELD_GAP: f32 = 12.0;

impl App {
    pub(crate) fn show_git_sidebar(&mut self) {
        self.preferences.right_projects = false;
        self.preferences.visible = true;
        self.preferences.tool = SidebarTool::Git;
    }

    pub(super) fn action_tip(&self, label: &str, action: Action) -> String {
        let keys = self.shortcut_label(action);
        if keys.is_empty() {
            label.to_string()
        } else {
            format!("{label} ({keys})")
        }
    }

    pub(super) fn header_left_width(&self, total: f32) -> f32 {
        let cap = (total - 300.0).max(80.0);
        if self.preferences.left_visible {
            self.project_width.min(cap)
        } else if cfg!(target_os = "macos") {
            200.0_f32.min(cap)
        } else {
            168.0_f32.min(cap)
        }
    }

    pub(super) fn sidebar_toggle(&mut self, ui: &mut egui::Ui, right: bool) {
        let (action, icon, label) = if right {
            (
                Action::ToggleRightSidebar,
                "PanelRight",
                "Toggle right sidebar",
            )
        } else {
            (Action::ToggleLeftSidebar, "PanelLeft", "Toggle sidebar")
        };
        let tip = appearance::shortcut_tip(label, &self.shortcut_label(action));
        let response = appearance::framed_icon(ui, icon, &tip);
        #[cfg(feature = "test-support")]
        diagnostics::record(
            ui.ctx(),
            if right {
                "toggle-right-sidebar"
            } else {
                "toggle-left-sidebar"
            },
            response.rect,
        );
        if response.clicked() {
            if right {
                self.toggle_right_sidebar();
            } else {
                self.toggle_left_sidebar();
            }
        }
    }

    pub(super) fn project_header_name(&self) -> String {
        self.selected_project()
            .map_or_else(|| "Terminator".to_string(), |project| project.name.clone())
    }

    /// macOS traffic lights and the Linux close, minimize, and maximize
    /// buttons share this width. Wider Linux buttons would steal the project
    /// name and fold the sidebar toggle into the menu at the default width.
    const WINDOW_CONTROL_RESERVE: f32 = 72.0;

    pub(super) fn window_controls(&mut self, ui: &mut egui::Ui) {
        let native = ui
            .input(|i| i.viewport().native_pixels_per_point)
            .unwrap_or(ui.ctx().pixels_per_point());
        let width = Self::WINDOW_CONTROL_RESERVE * native / ui.ctx().pixels_per_point();
        let row = ui.cursor();
        let height = appearance::HEADER_BUTTON.min(row.height());
        // macOS without the fixture harness consumes neither use below;
        // the underscore keeps plain builds warning-free.
        let _rect = egui::Rect::from_min_size(
            egui::pos2(row.left(), row.center().y - height * 0.5),
            egui::vec2(width, height),
        );
        ui.add_space(width);
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "window-controls", _rect);
        #[cfg(not(target_os = "macos"))]
        paint_window_controls(ui, _rect);
    }

    /// Left-align the project name; spare width is drag space between the
    /// name and the sidebar toggle, which stays on the right. The name is
    /// left out while the toolbar project switcher shows it. A very narrow
    /// sidebar folds the toggle into the menu. Player and Agents are in
    /// the right header tools.
    pub(super) fn project_header_cluster(
        &mut self,
        ui: &mut egui::Ui,
        toolbar_shows_project: bool,
    ) {
        let name = if toolbar_shows_project {
            String::new()
        } else {
            self.project_header_name()
        };
        let natural = project_title_width(ui, &name);
        let chrome = project_header_chrome(ui.available_width(), natural);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = PROJECT_HEADER_GAP;
            let (ProjectHeaderChrome::Toggle { name: width }
            | ProjectHeaderChrome::Menu { name: width }) = chrome;
            self.project_header_title(ui, &name, width);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = PROJECT_HEADER_GAP;
                match chrome {
                    ProjectHeaderChrome::Toggle { .. } => self.sidebar_toggle(ui, false),
                    ProjectHeaderChrome::Menu { .. } => self.project_header_menu(ui),
                }
                header_drag_space(ui);
            });
        });
    }

    pub(super) fn project_header_title(&mut self, ui: &mut egui::Ui, name: &str, width: f32) {
        if width <= 0.0 || name.is_empty() {
            return;
        }
        let response = ui.add_sized(
            [width, PROJECT_HEADER_SLOT],
            egui::Label::new(RichText::new(name).strong())
                .truncate()
                .sense(egui::Sense::drag()),
        );
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "project-header-name", response.rect);
        if response.drag_started() {
            begin_native_window_gesture(ui.ctx(), egui::ViewportCommand::StartDrag);
        }
    }

    pub(super) fn project_header_menu(&mut self, ui: &mut egui::Ui) {
        let response = appearance::framed_icon(ui, "Menu", "More");
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "project-header-menu", response.rect);
        egui::Popup::menu(&response)
            .style(appearance::menu_style)
            .show(|ui| {
                if self.header_updates_menu(ui) {
                    ui.close();
                }
                if self.header_sidebar_menu(ui) {
                    ui.close();
                }
            });
    }

    pub(super) fn header_sidebar_menu(&mut self, ui: &mut egui::Ui) -> bool {
        let label = if self.preferences.left_visible {
            "Hide sidebar"
        } else {
            "Show sidebar"
        };
        let shortcut = self.shortcut_label(Action::ToggleLeftSidebar);
        let clicked = appearance::menu_item(appearance::MenuItemInput {
            ui,
            label,
            icon: "PanelLeft",
            shortcut: &shortcut,
        })
        .clicked();
        if clicked {
            self.toggle_left_sidebar();
        }
        clicked
    }

    /// Single drag-band row: traffic lights, project label, and tools.
    /// The tab strip is a separate center panel below the sidebars' top
    /// edge so the sidebars run full height.
    pub(crate) fn window_header(&mut self, ui: &mut egui::Ui) {
        self.window_header_row(ui);
    }

    /// Top header row: traffic lights, project label, and tools. The middle
    /// is window drag space; tabs live in [`Self::window_header_tabs`].
    pub(super) fn window_header_row(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let left = self.header_left_width(rect.width());
        let right = self.preferences.width.min(rect.width() - left - 100.0);
        let left_rect =
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + left, rect.bottom()));
        let tools_rect =
            egui::Rect::from_min_max(egui::pos2(rect.right() - right, rect.top()), rect.max);
        let tabs_rect = egui::Rect::from_min_max(
            egui::pos2(left_rect.right(), rect.top() + 4.0),
            egui::pos2(tools_rect.left(), rect.bottom() - 4.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left_rect.shrink2(egui::vec2(4.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                self.window_controls(ui);
                self.project_header_cluster(ui, tabs_rect.width() >= TOOLBAR_MIN_WIDTH);
            },
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(tabs_rect), |ui| {
            ui.set_clip_rect(tabs_rect);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                self.toolbar_cluster(ui);
                header_drag_space(ui);
            });
        });
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(tools_rect.shrink2(egui::vec2(8.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| self.header_tools(ui),
        );
    }

    /// Center-only tab strip below the native drag band, where egui owns
    /// every gesture so tabs can be dragged to reorder. Shown as a top
    /// panel after the sidebars so the strip sits beside them, not above.
    pub(crate) fn window_header_tabs(&mut self, ui: &mut egui::Ui) {
        ui.set_clip_rect(ui.max_rect());
        if let Some(project) = self.selected.clone() {
            let mut workspace = self
                .layouts
                .remove(&project)
                .unwrap_or_else(Workspace::empty);
            self.workspace_bar(ui, &project, &mut workspace);
            self.layouts.insert(project, workspace);
        } else {
            header_drag_space(ui);
        }
        // Deferred native closes (`:q`, `:wq`, `:qa` from the file view)
        // run here: workspaces are checked back in, so the tabs resolve
        // again. Unconditional: with no project selected there is no
        // checkout, so floating close requests must still drain instead
        // of stalling with their windows open.
        self.drain_pending_native_close();
    }

    /// Main toolbar in the header's center: project switcher, branch
    /// (opens the Git sidebar; switching stays a Git-panel action), and
    /// Search Everywhere. Collapses away on narrow windows.
    pub(super) fn toolbar_cluster(&mut self, ui: &mut egui::Ui) {
        if ui.available_width() < TOOLBAR_MIN_WIDTH {
            return;
        }
        ui.spacing_mut().item_spacing.x = 4.0;
        let name = self.project_header_name();
        let chosen = appearance::text_menu_button(ui, &format!("{name} ▾"), |ui| {
            let mut chosen = None;
            for project in self.visible_projects() {
                let mark = if Some(&project.id) == self.selected.as_ref() {
                    "✓"
                } else {
                    ""
                };
                if appearance::menu_item(appearance::MenuItemInput {
                    ui,
                    label: &project.name,
                    icon: "Folder",
                    shortcut: mark,
                })
                .clicked()
                {
                    chosen = Some(project.id.clone());
                }
            }
            chosen
        });
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "toolbar-project", chosen.response.rect);
        if let Some(Some(project)) = chosen.inner {
            self.select_project(project);
        }
        if ui.available_width() < 220.0 {
            return;
        }
        let label = self.metadata.as_ref().and_then(|metadata| {
            let branch = metadata.branch.as_ref()?;
            Some(if metadata.worktree {
                format!("Worktree · {branch}")
            } else {
                branch.clone()
            })
        });
        if let Some(label) = label {
            let branch_button = appearance::icon_label_button(appearance::IconLabelButtonInput {
                ui,
                icon: "GitBranch",
                label: &label,
                height: appearance::HEADER_BUTTON,
            });
            #[cfg(feature = "test-support")]
            diagnostics::record(ui.ctx(), "toolbar-branch", branch_button.rect);
            if branch_button
                .on_hover_text("Open the Git sidebar")
                .clicked()
            {
                self.show_git_sidebar();
            }
        }
        self.phone_attached_chip(ui);
        self.toolbar_search(ui);
    }

    /// Search everywhere: a field-like button centred in the header's middle
    /// region, with drag space on each side. Where it does not fit after
    /// the branch, the plain Search icon takes its place.
    pub(super) fn toolbar_search(&mut self, ui: &mut egui::Ui) {
        let keys = self.shortcut_label(Action::OpenPalette);
        let tip = self.action_tip(SEARCH_LABEL, Action::OpenPalette);
        let width = appearance::search_field_width(ui, SEARCH_LABEL, &keys).max(SEARCH_FIELD_MIN);
        let region = ui.max_rect();
        let left = ui.cursor().left();
        let spacing = ui.spacing().item_spacing.x;
        let search = if region.right() - left - SEARCH_FIELD_GAP >= width {
            let start = (region.center().x - width * 0.5)
                .max(left + SEARCH_FIELD_GAP)
                .min(region.right() - width);
            let lead = start - left - spacing;
            if lead > 0.0 {
                ui.allocate_ui_with_layout(
                    egui::vec2(lead, ui.available_height()),
                    egui::Layout::left_to_right(egui::Align::Center),
                    header_drag_space,
                );
            }
            appearance::search_field_button(appearance::SearchFieldButtonInput {
                ui,
                label: SEARCH_LABEL,
                keys: &keys,
                tip: &tip,
                width,
            })
        } else {
            appearance::framed_icon(ui, "Search", &tip)
        };
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "toolbar-search", search.rect);
        if search.clicked() {
            self.open_command_palette();
        }
    }

    pub(super) fn header_tools(&mut self, ui: &mut egui::Ui) {
        self.note_agent_bar_badge(ui);
        ui.spacing_mut().item_spacing.x = HEADER_GAP;
        let HeaderToolBounds { budget, toggle } = header_tool_bounds(ui);
        ui.set_max_width(budget);
        let visible = header_visible_count(budget, HEADER_ACTIONS.len());
        self.paint_visible_header_actions(ui, visible);
        self.paint_header_overflow(ui, visible);
        header_drag_space(ui);
        self.paint_header_toggle(ui, toggle);
    }

    pub(super) fn paint_visible_header_actions(&mut self, ui: &mut egui::Ui, visible: usize) {
        for action in HEADER_ACTIONS.iter().take(visible).copied() {
            self.paint_header_action(ui, action);
        }
    }

    pub(super) fn paint_header_overflow(&mut self, ui: &mut egui::Ui, visible: usize) {
        if visible >= HEADER_ACTIONS.len() {
            return;
        }
        let Some(hidden) = HEADER_ACTIONS.get(visible..) else {
            return;
        };
        let response = appearance::framed_icon(ui, "Menu", "More");
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "header-overflow", response.rect);
        egui::Popup::menu(&response)
            .style(appearance::menu_style)
            .show(|ui| {
                for action in hidden {
                    if self.header_menu_choice(ui, *action) {
                        ui.close();
                    }
                }
            });
    }

    pub(super) fn paint_header_toggle(&mut self, ui: &mut egui::Ui, toggle: egui::Rect) {
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(toggle)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| self.sidebar_toggle(ui, true),
        );
    }

    pub(super) fn paint_header_action(&mut self, ui: &mut egui::Ui, action: HeaderAction) {
        // Player and the bell paint their own state: selected fill, badge.
        if matches!(action, HeaderAction::Player) {
            self.header_player_button(ui);
            return;
        }
        if matches!(action, HeaderAction::Agents) {
            self.header_agents_button(ui);
            return;
        }
        let view = header_action_view(action);
        let response = appearance::framed_icon(ui, view.icon, &self.header_tip(action));
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), view.target, response.rect);
        if response.clicked() {
            self.run_header_action(action);
        }
    }

    pub(super) fn header_menu_choice(&mut self, ui: &mut egui::Ui, action: HeaderAction) -> bool {
        // Player and Agents keep their own menu items (Agents shows its summary).
        if matches!(action, HeaderAction::Player) {
            return self.header_player_menu(ui);
        }
        if matches!(action, HeaderAction::Agents) {
            return self.header_agents_menu(ui);
        }
        let view = header_action_view(action);
        let mark = self.header_menu_mark(action);
        let response = appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: view.label,
            icon: view.icon,
            shortcut: &mark,
        });
        #[cfg(feature = "test-support")]
        diagnostics::record_ui(ui, view.target, response.rect);
        if response.clicked() {
            self.run_header_action(action);
            true
        } else {
            false
        }
    }

    pub(super) fn header_tip(&self, action: HeaderAction) -> String {
        appearance::shortcut_tip(
            header_action_view(action).label,
            &self.header_menu_mark(action),
        )
    }

    pub(super) fn header_menu_mark(&self, action: HeaderAction) -> String {
        match action {
            HeaderAction::IdeMode if self.preferences.ide_mode => "✓".into(),
            HeaderAction::Player if self.player_active() => "✓".into(),
            HeaderAction::Agents if self.left_agents_shown() => "✓".into(),
            HeaderAction::Player | HeaderAction::Agents => String::new(),
            HeaderAction::Settings => self.shortcut_label(Action::OpenSettings),
            HeaderAction::IdeMode => self.shortcut_label(Action::ToggleIdeMode),
        }
    }

    pub(super) fn run_header_action(&mut self, action: HeaderAction) {
        match action {
            HeaderAction::Player => self.open_player_from_chrome(),
            HeaderAction::Agents => self.toggle_left_agents(),
            HeaderAction::IdeMode => self.toggle_ide_mode(),
            HeaderAction::Settings => self.open_settings(),
        }
    }
}
