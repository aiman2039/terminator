//! Swarm Board workspace tab: header controls, owner decisions banner,
//! quick-add bar, 5-column task board, and thread inspector.
use super::columns::paint_columns;
use super::{SWARM_TAB_TITLE, SwarmAct, inspector, new_form};
use crate::*;
use std::collections::HashMap;
use terminator_core::swarm::{
    BoardSnapshot, CHANNEL_DECISIONS, MAX_WORKERS, RunnerStatus, Task, TaskState,
};

impl App {
    /// Renders the Agent Swarm Board workspace tab (`DocumentKind::Swarm`).
    pub(crate) fn swarm_board_view(&mut self, ui: &mut egui::Ui) {
        self.poll_swarm_boards(ui.ctx());
        let mut act = None;
        egui::Frame::new().inner_margin(12).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            self.paint_swarm_header(ui, &mut act);
            ui.add_space(8.0);
            if self.swarm.new_form.open {
                let models = crate::agent_launch::reported_models(&self.state);
                self.poll_remote_agents(ui.ctx());
                let draft = &self.swarm.new_form;
                let hosts = self.worker_hosts(&draft.worker, &draft.remote);
                let input = new_form::FormInput {
                    starting: self.swarm.starting.is_some(),
                    models: &models,
                    hosts: hosts.as_deref(),
                };
                new_form::paint_new_form(ui, &mut self.swarm.new_form, &input, &mut act);
                ui.add_space(8.0);
            }
            self.paint_swarm_body(ui, &mut act);
        });
        self.swarm_remove_dialog(ui.ctx(), &mut act);
        if let Some(act) = act {
            self.apply_swarm_act(act);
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

    fn paint_swarm_header(&mut self, ui: &mut egui::Ui, act: &mut Option<SwarmAct>) {
        let current = self.current_swarm().cloned();
        let boards: Vec<(String, String, RunnerStatus)> = self
            .swarm
            .boards
            .iter()
            .map(|b| (b.config.id.clone(), b.config.name.clone(), b.status))
            .collect();
        ui.horizontal(|ui| {
            ui.strong(SWARM_TAB_TITLE);
            if !boards.is_empty() {
                let active_label = current
                    .as_ref()
                    .map_or_else(|| "Select board".to_owned(), |b| b.config.name.clone());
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
            if let Some(board) = &current {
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
                paint_more_menu(ui, current.as_ref(), act);
                if appearance::sidebar_action(ui, "RefreshCw", "Refresh board").clicked() {
                    *act = Some(SwarmAct::Refresh);
                }
                if let Some(board) = &current {
                    ui.add_space(8.0);
                    let busy = self.swarm.action.is_some() || self.swarm.starting.is_some();
                    paint_board_controls(ui, board, busy, act);
                }
            });
        });
    }

    fn paint_swarm_body(&mut self, ui: &mut egui::Ui, act: &mut Option<SwarmAct>) {
        let Some(board) = self.current_swarm().cloned() else {
            paint_no_boards(ui, act);
            return;
        };

        // Goal & Lead quick bar.
        ui.horizontal_wrapped(|ui| {
            ui.weak("Goal:");
            ui.label(&board.config.goal);
            if let Some(lead_sid) = &board.config.lead_session
                && ui.small_button("Lead terminal").clicked()
            {
                *act = Some(SwarmAct::FocusSession(lead_sid.clone()));
            }
            // The lead plans tasks; adding one by hand is the exception.
            if !self.swarm.quick_task.open && ui.small_button("Add task…").clicked() {
                self.swarm.quick_task.open = true;
            }
        });
        ui.add_space(6.0);
        self.paint_swarm_activity(ui, &board, act);

        // Escalated owner decisions banner.
        paint_decisions_banner(ui, &board, &mut self.swarm.decision_drafts, act);

        if self.swarm.quick_task.open {
            paint_quick_add(ui, &board, &mut self.swarm.quick_task, act);
            ui.add_space(8.0);
        }

        // Main board columns + optional right-side thread inspector.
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
                paint_columns(ui, &board, selected_task.as_deref(), act);
            });
            if let Some(task) = inspector_task {
                ui.separator();
                ui.allocate_ui(egui::vec2(inspector_w, ui.available_height()), |ui| {
                    let msgs = board
                        .messages
                        .get(&task.key)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    inspector::paint_inspector(
                        ui,
                        &inspector::InspectorInput {
                            board: &board,
                            task,
                            messages: msgs,
                        },
                        &mut self.swarm.reply_draft,
                        act,
                    );
                });
            }
        });
    }
}

fn paint_no_boards(ui: &mut egui::Ui, act: &mut Option<SwarmAct>) {
    ui.add_space(16.0);
    ui.weak("No swarm boards yet for this project.");
    ui.add_space(6.0);
    let start = ui.button("Start your first Agent Swarm…");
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
        if ui
            .add_enabled(!busy, egui::Button::new(label))
            .on_hover_text(
                "Run this board again: claimed tasks return to the queue and the lead restarts.",
            )
            .clicked()
        {
            *act = Some(SwarmAct::Resume(board.config.id.clone()));
        }
        return;
    }
    if ui
        .add_enabled(!busy, egui::Button::new("Stop"))
        .on_hover_text(if board.remote_workers.is_empty() {
            "Stop the lead and workers. Resume picks up where it left off."
        } else {
            "Stop the lead and the workers on this computer. Remote agents finish the task they have; Resume reads their results."
        })
        .clicked()
    {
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

fn paint_decisions_banner(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    drafts: &mut HashMap<String, String>,
    act: &mut Option<SwarmAct>,
) {
    let open: Vec<&Task> = board
        .tasks
        .iter()
        .filter(|t| t.channel == CHANNEL_DECISIONS && t.state == TaskState::Blocked)
        .collect();
    if open.is_empty() {
        return;
    }
    let warn = ui.visuals().warn_fg_color;
    egui::Frame::new()
        .fill(warn.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, warn))
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
        .inner_margin(10)
        .show(ui, |ui| {
            ui.colored_label(warn, format!("Owner decisions waiting ({})", open.len()));
            for task in open {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&task.key);
                    ui.label(&task.brief);
                });
                let draft = drafts.entry(task.key.clone()).or_default();
                ui.horizontal(|ui| {
                    ui.add(
                        appearance::singleline(draft)
                            .desired_width(320.0)
                            .hint_text("Type your decision…"),
                    );
                    if ui.button("Approve & Answer").clicked() {
                        *act = Some(SwarmAct::Decide(board.dir.clone(), task.key.clone()));
                    }
                });
            }
        });
    ui.add_space(8.0);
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
        if ui.button("Add task").clicked() {
            *act = Some(SwarmAct::AddTask(board.dir.clone()));
        }
        if ui.button("Cancel").clicked() {
            draft.open = false;
        }
    });
}
