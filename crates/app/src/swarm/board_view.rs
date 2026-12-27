//! Swarm Board workspace tab: unified summary card, owner decisions banner,
//! quick-add bar, 5-column task board, and thread inspector.
use super::columns::paint_columns;
use super::{SWARM_TAB_TITLE, SwarmAct, board_title, decisions, inspector, new_form, summary};
use crate::*;
use terminator_core::swarm::{BoardSnapshot, MAX_WORKERS, RunnerStatus, Task, TaskState};

/// Below this width the board controls get their own row.
const WIDE_HEADER: f32 = 760.0;
/// Least height of the columns and the task thread.
const MIN_BODY_HEIGHT: f32 = 320.0;
/// Below this width an open task takes the place of the columns.
const WIDE_BODY: f32 = 640.0;

impl App {
    /// Renders the Agent Swarm Board workspace tab (`DocumentKind::Swarm`).
    pub(crate) fn swarm_board_view(&mut self, ui: &mut egui::Ui) {
        self.poll_swarm_boards(ui.ctx());
        let mut act = None;
        if self.swarm.new_form.open {
            let models = crate::agent_launch::reported_models(&self.state);
            self.poll_remote_agents(ui.ctx());
            let draft = &self.swarm.new_form;
            let hosts = self.worker_hosts(&draft.worker, &draft.remote);
            let input = new_form::FormInput {
                theme: &self.theme,
                starting: self.swarm.starting.is_some(),
                models: &models,
                hosts: hosts.as_deref(),
            };
            new_form::paint_new_form(ui, &mut self.swarm.new_form, &input, &mut act);
        } else {
            egui::Frame::new().inner_margin(12).show(ui, |ui| {
                // A short pane scrolls the page: the columns keep a usable
                // height below the summary and the decisions.
                egui::ScrollArea::vertical()
                    .id_salt("swarm-page-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let current = self.current_swarm().cloned();
                        self.paint_summary_card(ui, current.as_ref(), &mut act);
                        ui.add_space(8.0);
                        self.paint_swarm_body(ui, current.as_ref(), &mut act);
                    });
            });
        }
        self.swarm_remove_dialog(ui.ctx(), &mut act);
        if let Some(act) = act {
            self.apply_swarm_act(ui.ctx(), act);
        }
    }

    /// Removing deletes the board's tasks and threads, and its Trash button
    /// takes Stop's place once the runner ends, so a second click must not
    /// delete it.
    fn swarm_remove_dialog(&mut self, ctx: &egui::Context, act: &mut Option<SwarmAct>) {
        let Some(id) = self.swarm.confirm_remove.clone() else {
            return;
        };
        let window = self.popups.window(ctx, "Remove swarm board?");
        let dialog = appearance::Confirm::new(
            "Remove this swarm board?",
            "Its tasks, threads, and history are deleted. Terminals and worktrees stay.",
        )
        .cancel(appearance::ConfirmButton::new("Keep"))
        .destructive(appearance::ConfirmButton::new("Remove board"));
        match appearance::confirm(ctx, window, dialog, |_| {}) {
            Some(appearance::ConfirmAnswer::Destructive) => *act = Some(SwarmAct::Remove(id)),
            Some(_) => *act = Some(SwarmAct::KeepBoard),
            None => {}
        }
    }

    fn current_swarm(&self) -> Option<&BoardSnapshot> {
        let selected = self.swarm.selected_board.as_deref()?;
        self.swarm
            .boards
            .iter()
            .find(|board| board.config.id == selected)
    }

    /// Unified framed summary card: header controls, segmented progress bar,
    /// goal + quick actions, and live activity line.
    fn paint_summary_card(
        &mut self,
        ui: &mut egui::Ui,
        current: Option<&BoardSnapshot>,
        act: &mut Option<SwarmAct>,
    ) {
        let stroke = egui::Stroke::new(
            self.theme.border_width.max(1.0),
            appearance::color(&self.theme.border),
        );
        egui::Frame::new()
            .fill(appearance::color(&self.theme.surface))
            .stroke(stroke)
            .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
            .inner_margin(10)
            .show(ui, |ui| {
                self.paint_swarm_header(ui, current, act);
                if let Some(board) = current {
                    ui.add_space(6.0);
                    let adding = &mut self.swarm.quick_task.open;
                    summary::paint_progress_row(ui, (&self.theme, board), adding, act);
                    ui.add_space(6.0);
                    summary::paint_goal(ui, board);
                    ui.add_space(4.0);
                    self.paint_swarm_activity(ui, board);
                }
            });
    }

    fn paint_swarm_header(
        &mut self,
        ui: &mut egui::Ui,
        current: Option<&BoardSnapshot>,
        act: &mut Option<SwarmAct>,
    ) {
        let boards: Vec<(String, String, RunnerStatus)> = self
            .swarm
            .boards
            .iter()
            .map(|b| (b.config.id.clone(), board_title(&b.config), b.status))
            .collect();
        let wide = ui.available_width() >= WIDE_HEADER;
        let row = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            if wide {
                ui.horizontal(|ui| add(ui));
            } else {
                ui.horizontal_wrapped(|ui| add(ui));
            }
        };
        row(ui, &mut |ui| {
            ui.strong(SWARM_TAB_TITLE);
            if !boards.is_empty() {
                let active_label =
                    current.map_or_else(|| "Select board".to_owned(), |b| board_title(&b.config));
                egui::ComboBox::from_id_salt("swarm-board-picker")
                    .truncate()
                    .selected_text(active_label)
                    .show_ui(ui, |ui| {
                        for (id, name, status) in &boards {
                            let label = format!("{name} ({})", status.label());
                            let selected =
                                self.swarm.selected_board.as_deref() == Some(id.as_str());
                            if ui.selectable_label(selected, label).clicked() {
                                *act = Some(SwarmAct::SelectBoard(id.clone()));
                            }
                        }
                    });
            }
            if let Some(board) = current {
                if !wide {
                    ui.end_row();
                }
                paint_status_badge(ui, &self.theme, board.status);
                if board.status == RunnerStatus::RunnerGone {
                    ui.weak(format!(
                        "· Runner exited; see swarm-logs/{}.log",
                        board.config.id
                    ));
                }
            }
            if wide {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.paint_header_controls(ui, current, act);
                });
            }
        });
        if !wide {
            appearance::footer_row(ui, |ui| self.paint_header_controls(ui, current, act));
        }
    }

    /// Right-to-left: the menu, Refresh, then the board controls.
    fn paint_header_controls(
        &self,
        ui: &mut egui::Ui,
        current: Option<&BoardSnapshot>,
        act: &mut Option<SwarmAct>,
    ) {
        paint_more_menu(ui, current, act);
        if appearance::sidebar_action(ui, "RefreshCw", "Refresh board").clicked() {
            *act = Some(SwarmAct::Refresh);
        }
        if let Some(board) = current {
            ui.add_space(8.0);
            let busy = self.swarm.starting.is_some();
            paint_board_controls(ui, board, busy, act);
        }
    }

    fn paint_swarm_body(
        &mut self,
        ui: &mut egui::Ui,
        current: Option<&BoardSnapshot>,
        act: &mut Option<SwarmAct>,
    ) {
        let Some(board) = current else {
            paint_no_boards(ui, act);
            return;
        };

        decisions::paint_decisions_banner(ui, (&self.theme, board), act);

        if self.swarm.quick_task.open {
            summary::paint_quick_add(ui, board, &mut self.swarm.quick_task, act);
            ui.add_space(8.0);
        }

        let selected_task = self.swarm.selected_task.clone();
        let inspector_task = selected_task
            .as_deref()
            .and_then(|key| board.tasks.iter().find(|t| t.key == key));

        let total_w = ui.available_width();
        let show_inspector = inspector_task.is_some();
        let only_inspector = show_inspector && total_w < WIDE_BODY;
        let inspector_w = if only_inspector {
            total_w
        } else if show_inspector {
            (total_w * 0.34).clamp(280.0, 420.0)
        } else {
            0.0
        };
        let columns_w = (total_w - inspector_w - if show_inspector { 24.0 } else { 0.0 }).max(0.0);

        // The task can be below the fold: a click must show its thread.
        let opened = inspector_task.is_some() && self.swarm.shown_task != selected_task;
        self.swarm.shown_task = inspector_task.map(|task| task.key.clone());
        let height = ui.available_height().max(MIN_BODY_HEIGHT);
        // `allocate_ui` would keep the row's left-to-right layout.
        let column = egui::Layout::top_down(egui::Align::Min);
        let body = ui.horizontal_top(|ui| {
            if !only_inspector {
                ui.allocate_ui_with_layout(egui::vec2(columns_w, height), column, |ui| {
                    paint_columns(ui, (&self.theme, board), selected_task.as_deref(), act);
                });
            }
            if let Some(task) = inspector_task {
                if !only_inspector {
                    ui.separator();
                }
                ui.allocate_ui_with_layout(egui::vec2(inspector_w, height), column, |ui| {
                    ui.set_max_size(egui::vec2(inspector_w, height));
                    self.paint_task_thread(ui, (board, task), act);
                });
            }
        });
        if opened {
            body.response.scroll_to_me(None);
        }
    }

    fn paint_task_thread(
        &mut self,
        ui: &mut egui::Ui,
        (board, task): (&BoardSnapshot, &Task),
        act: &mut Option<SwarmAct>,
    ) {
        let messages = board
            .messages
            .get(&task.key)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let agent = task.session_id.as_ref().and_then(|sid| {
            let session = self.state.sessions.iter().find(|s| s.id == *sid)?;
            let presented = self.present_session(sid);
            Some(inspector::AgentSummary {
                label: session.label.clone(),
                kind: presented.brand_label.clone(),
                status: presented.status_label.clone(),
                session_live: session.lifecycle.live(),
                live: session.lifecycle.live() && presented.live,
            })
        });
        let input = inspector::InspectorInput {
            theme: &self.theme,
            board,
            task,
            messages,
            agent: agent.as_ref(),
        };
        let draft = self.swarm.reply_drafts.entry(task.key.clone()).or_default();
        inspector::paint_inspector(ui, &input, draft, act);
    }
}

fn paint_no_boards(ui: &mut egui::Ui, act: &mut Option<SwarmAct>) {
    ui.add_space(16.0);
    ui.weak("No swarm boards yet for this project.");
    ui.add_space(6.0);
    let start = appearance::primary_button(ui, "Start your first Agent Swarm…");
    #[cfg(feature = "test-support")]
    diagnostics::record(ui.ctx(), "swarm-first", start.rect);
    if start.clicked() {
        *act = Some(SwarmAct::OpenNewForm);
    }
}

/// New swarm, the skill command, and removal. Remove lives here, away from
/// Stop and Resume, so it is never one click from the main controls.
fn paint_more_menu(ui: &mut egui::Ui, board: Option<&BoardSnapshot>, act: &mut Option<SwarmAct>) {
    appearance::icon_menu_button(ui, "EllipsisVertical", |ui| {
        let item = |ui: &mut egui::Ui, label, icon| {
            appearance::menu_item(appearance::MenuItemInput {
                ui,
                label,
                icon,
                shortcut: "",
            })
            .clicked()
        };
        if item(ui, "New swarm…", "Plus") {
            *act = Some(SwarmAct::OpenNewForm);
            ui.close();
        }
        if item(ui, "Show agent skill command", "Copy") {
            *act = Some(SwarmAct::CopySkill);
            ui.close();
        }
        if let Some(board) = board
            && board.status != RunnerStatus::Running
        {
            ui.separator();
            if item(ui, "Remove board…", "Trash") {
                *act = Some(SwarmAct::AskRemove(board.config.id.clone()));
                ui.close();
            }
        }
    });
}

/// Right-to-left: Stop or Resume, then the worker stepper.
fn paint_board_controls(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    busy: bool,
    act: &mut Option<SwarmAct>,
) {
    if board.status != RunnerStatus::Running {
        let label = if board.status == RunnerStatus::RunnerGone {
            "Restart"
        } else {
            "Resume"
        };
        let btn = ui
            .add_enabled_ui(!busy, |ui| appearance::secondary_button(ui, label))
            .inner
            .on_hover_text(
                "Run this board again: claimed tasks return to the queue and the lead restarts.",
            );
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "swarm-resume", btn.rect);
        if btn.clicked() {
            *act = Some(SwarmAct::Resume(board.config.id.clone()));
        }
        return;
    }
    let stop_tip = if board.remote_workers.is_empty() {
        "Stop the lead and workers. Resume picks up where it left off."
    } else {
        "Stop the lead and the workers on this computer. Remote agents finish the task they have; Resume reads their results."
    };
    let stop = ui
        .add_enabled_ui(!busy, |ui| appearance::danger_button(ui, "Stop"))
        .inner
        .on_hover_text(stop_tip);
    if stop.clicked() {
        *act = Some(SwarmAct::Stop(board.dir.clone()));
    }
    ui.add_space(8.0);
    let limit = board.config.max_workers;
    // Right-to-left, so it reads "Workers − 0 / 3 +".
    if ui
        .add_enabled(limit < MAX_WORKERS, egui::Button::new("+").small())
        .on_hover_text("Allow one more worker")
        .clicked()
    {
        *act = Some(SwarmAct::SetLimit(
            board.dir.clone(),
            limit.saturating_add(1),
        ));
    }
    let (local, remote, hover) = workers_hover(board);
    let label = if remote == 0 {
        format!("{local} / {limit}")
    } else {
        format!("{local} / {limit} · +{remote} remote")
    };
    ui.label(egui::RichText::new(label).strong())
        .on_hover_text(hover);
    if ui
        .add_enabled(limit > 1, egui::Button::new("−").small())
        .on_hover_text("Allow one fewer worker")
        .clicked()
    {
        *act = Some(SwarmAct::SetLimit(
            board.dir.clone(),
            limit.saturating_sub(1),
        ));
    }
    ui.weak("Workers").on_hover_text("Workers active / max");
}

/// Local active count, remote active count, and the tooltip. Only local
/// workers count against `max_workers`.
fn workers_hover(board: &BoardSnapshot) -> (usize, usize, String) {
    let claimed: Vec<&Task> = board
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::Claimed)
        .collect();
    let (remote, local): (Vec<&Task>, Vec<&Task>) = claimed.into_iter().partition(|t| {
        board
            .placements
            .get(&t.key)
            .is_some_and(|p| p.run.is_some())
    });
    if board.remote_workers.is_empty() {
        return (local.len(), 0, "Local workers active / max".to_owned());
    }
    let names: std::collections::BTreeSet<&str> = board
        .remote_workers
        .iter()
        .map(|worker| worker.name.as_str())
        .collect();
    (
        local.len(),
        remote.len(),
        format!(
            "Local {} active / {} max · remote {} of {} active · {}",
            local.len(),
            board.config.max_workers,
            remote.len(),
            board.remote_workers.len(),
            names.into_iter().collect::<Vec<_>>().join(", ")
        ),
    )
}

fn paint_status_badge(ui: &mut egui::Ui, theme: &AppearanceConfig, status: RunnerStatus) {
    let color = appearance::color(match status {
        RunnerStatus::Running => &theme.status_running,
        RunnerStatus::RunnerGone => &theme.status_waiting,
        RunnerStatus::Stopped => &theme.secondary,
    });
    let label = match status {
        RunnerStatus::Running => "● Running",
        RunnerStatus::RunnerGone => "▲ Runner exited",
        RunnerStatus::Stopped => "■ Stopped",
    };
    let _badge = egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            let text = egui::RichText::new(label).color(color);
            ui.add(egui::Label::new(text).extend());
        });
    #[cfg(feature = "test-support")]
    diagnostics::record(ui.ctx(), "swarm-status", _badge.response.rect);
}
