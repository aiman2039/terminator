//! Swarm Board workspace tab: unified summary card, owner decisions banner,
//! quick-add bar, 5-column task board, and thread inspector.
use super::columns::{paint_columns, state_color};
use super::{SWARM_TAB_TITLE, SwarmAct, decisions, inspector, new_form};
use crate::*;
use terminator_core::swarm::{BoardSnapshot, MAX_WORKERS, RunnerStatus, Task, TaskState};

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
                ui.set_min_size(ui.available_size());
                let current = self.current_swarm().cloned();
                self.paint_summary_card(ui, current.as_ref(), &mut act);
                ui.add_space(8.0);
                self.paint_swarm_body(ui, current.as_ref(), &mut act);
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
                    paint_progress_row(ui, &self.theme, board);
                    ui.add_space(6.0);
                    self.paint_goal_row(ui, board, act);
                    ui.add_space(4.0);
                    self.paint_swarm_activity(ui, board, act);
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
            .map(|b| (b.config.id.clone(), b.config.name.clone(), b.status))
            .collect();
        ui.horizontal(|ui| {
            ui.strong(SWARM_TAB_TITLE);
            if !boards.is_empty() {
                let active_label =
                    current.map_or_else(|| "Select board".to_owned(), |b| b.config.name.clone());
                egui::ComboBox::from_id_salt("swarm-board-picker")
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
                paint_status_badge(ui, &self.theme, board.status);
                if board.config.auto_worktree {
                    ui.weak("· Auto worktree");
                }
                if board.status == RunnerStatus::RunnerGone {
                    ui.weak(format!(
                        "· Runner exited; see swarm-logs/{}.log",
                        board.config.id
                    ));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                paint_more_menu(ui, current, act);
                if appearance::sidebar_action(ui, "RefreshCw", "Refresh board").clicked() {
                    *act = Some(SwarmAct::Refresh);
                }
                if let Some(board) = current {
                    ui.add_space(8.0);
                    let busy = self.swarm.starting.is_some();
                    paint_board_controls(ui, board, busy, act);
                }
            });
        });
    }

    fn paint_goal_row(
        &mut self,
        ui: &mut egui::Ui,
        board: &BoardSnapshot,
        act: &mut Option<SwarmAct>,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Goal:");
            ui.label(&board.config.goal);
            if let Some(lead_sid) = &board.config.lead_session
                && appearance::secondary_button(ui, "Lead terminal").clicked()
            {
                *act = Some(SwarmAct::FocusSession(lead_sid.clone()));
            }
            // The lead plans tasks; adding one by hand is the exception.
            if !self.swarm.quick_task.open && appearance::secondary_button(ui, "+ Task").clicked() {
                self.swarm.quick_task.open = true;
            }
        });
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

        decisions::paint_decisions_banner(
            ui,
            (&self.theme, board),
            &mut self.swarm.decision_drafts,
            act,
        );

        if self.swarm.quick_task.open {
            paint_quick_add(ui, board, &mut self.swarm.quick_task, act);
            ui.add_space(8.0);
        }

        let selected_task = self.swarm.selected_task.clone();
        let inspector_task = selected_task
            .as_deref()
            .and_then(|key| board.tasks.iter().find(|t| t.key == key));

        let total_w = ui.available_width();
        let show_inspector = inspector_task.is_some();
        let inspector_w = if show_inspector {
            (total_w * 0.34).clamp(280.0, 420.0)
        } else {
            0.0
        };
        let columns_w =
            (total_w - inspector_w - if show_inspector { 12.0 } else { 0.0 }).max(320.0);

        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2(columns_w, ui.available_height()), |ui| {
                paint_columns(ui, (&self.theme, board), selected_task.as_deref(), act);
            });
            if let Some(task) = inspector_task {
                ui.separator();
                ui.allocate_ui(egui::vec2(inspector_w, ui.available_height()), |ui| {
                    let msgs = board
                        .messages
                        .get(&task.key)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    let draft = self.swarm.reply_drafts.entry(task.key.clone()).or_default();
                    inspector::paint_inspector(
                        ui,
                        &inspector::InspectorInput {
                            theme: &self.theme,
                            board,
                            task,
                            messages: msgs,
                        },
                        draft,
                        act,
                    );
                });
            }
        });
    }
}

fn paint_progress_row(ui: &mut egui::Ui, theme: &AppearanceConfig, board: &BoardSnapshot) {
    let total = board.tasks.len();
    let count = |state| board.tasks.iter().filter(|t| t.state == state).count();
    let done = count(TaskState::Done);
    let claimed = count(TaskState::Claimed);
    let blocked = count(TaskState::Blocked);
    let failed = count(TaskState::Failed);
    let ready = count(TaskState::Ready);

    let mut summary = format!("{done} of {total} done · {claimed} active · {blocked} blocked");
    if failed > 0 {
        summary.push_str(&format!(" · {failed} failed"));
    }
    ui.horizontal(|ui| {
        ui.weak(summary);
    });
    ui.add_space(3.0);
    let bar_h = 6.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(40.0), bar_h),
        egui::Sense::hover(),
    );
    let radius = egui::CornerRadius::same(appearance::RADIUS_XSMALL);
    ui.painter()
        .rect_filled(rect, radius, ui.visuals().faint_bg_color);
    if total == 0 {
        return;
    }
    let segments = [
        (done, state_color(theme, TaskState::Done)),
        (claimed, state_color(theme, TaskState::Claimed)),
        (blocked, state_color(theme, TaskState::Blocked)),
        (failed, state_color(theme, TaskState::Failed)),
        (
            ready,
            state_color(theme, TaskState::Ready).gamma_multiply(0.45),
        ),
    ];
    let mut x = rect.min.x;
    for (n, color) in segments {
        if n == 0 {
            continue;
        }
        let w = rect.width() * (n as f32 / total as f32);
        let seg = egui::Rect::from_min_max(
            egui::pos2(x, rect.min.y),
            egui::pos2((x + w).min(rect.max.x), rect.max.y),
        );
        ui.painter().rect_filled(seg, radius, color);
        x += w;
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
    // Right-to-left, so the stepper reads "Workers 1 active · − 3 +".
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
    ui.label(egui::RichText::new(limit.to_string()).strong())
        .on_hover_text("Most workers running at once");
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
    paint_active_workers(ui, board);
}

/// Right-to-left: the workers here, then the remote agents.
fn paint_active_workers(ui: &mut egui::Ui, board: &BoardSnapshot) {
    let (remote, local): (Vec<&Task>, Vec<&Task>) = board
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::Claimed)
        .partition(|t| {
            board
                .placements
                .get(&t.key)
                .is_some_and(|p| p.run.is_some())
        });
    if board.remote_workers.is_empty() {
        ui.weak(format!("Workers {} active · max", local.len()));
        return;
    }
    ui.weak(format!("This computer {} active · max", local.len()));
    let names: std::collections::BTreeSet<&str> = board
        .remote_workers
        .iter()
        .map(|worker| worker.name.as_str())
        .collect();
    let names: Vec<&str> = names.into_iter().collect();
    ui.weak(format!(
        "Remote {} of {} active ·",
        remote.len(),
        board.remote_workers.len()
    ))
    .on_hover_text(names.join(", "));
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
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.colored_label(color, label);
        });
}

fn paint_quick_add(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    draft: &mut super::QuickTaskDraft,
    act: &mut Option<SwarmAct>,
) {
    if draft.role.is_empty() {
        "worker".clone_into(&mut draft.role);
    }
    ui.horizontal(|ui| {
        ui.add(
            appearance::singleline(&mut draft.key)
                .desired_width(110.0)
                .hint_text("task-key"),
        );
        egui::ComboBox::from_id_salt("swarm-quick-role")
            .width(86.0)
            .selected_text(&draft.role)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut draft.role, "worker".to_owned(), "worker");
                ui.selectable_value(&mut draft.role, "reviewer".to_owned(), "reviewer");
            });
        ui.add(
            appearance::singleline(&mut draft.brief)
                .desired_width(280.0)
                .hint_text("Brief: what to build + test command"),
        );
        ui.add(
            appearance::singleline(&mut draft.needs)
                .desired_width(110.0)
                .hint_text("needs: a,b"),
        );
        if appearance::primary_button(ui, "Add task").clicked() {
            *act = Some(SwarmAct::AddTask(board.dir.clone()));
        }
        if appearance::secondary_button(ui, "Cancel").clicked() {
            draft.open = false;
        }
    });
}
