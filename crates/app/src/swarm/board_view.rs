//! Swarm Board workspace tab: header controls, owner decisions banner,
//! quick-add bar, 5-column task board, and thread inspector.
use super::{SWARM_TAB_TITLE, SwarmAct, inspector, new_form};
use crate::*;
use std::collections::HashMap;
use terminator_core::swarm::{
    BoardSnapshot, CHANNEL_DECISIONS, CHANNEL_WORK, RunnerStatus, Task, TaskState,
};

const COLUMNS: [(TaskState, &str); 5] = [
    (TaskState::Ready, "Ready"),
    (TaskState::Claimed, "Claimed"),
    (TaskState::Blocked, "Blocked"),
    (TaskState::Done, "Done"),
    (TaskState::Failed, "Failed"),
];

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
                new_form::paint_new_form(
                    ui,
                    &mut self.swarm.new_form,
                    self.swarm.starting.is_some(),
                    &mut act,
                );
                ui.add_space(8.0);
            }
            self.paint_swarm_body(ui, &mut act);
        });
        if let Some(act) = act {
            self.apply_swarm_act(act);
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
                paint_status_badge(ui, board.status);
                if board.config.auto_worktree {
                    ui.weak("· Auto worktree");
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if appearance::sidebar_action(ui, "Plus", "New Swarm…").clicked() {
                    *act = Some(SwarmAct::OpenNewForm);
                }
                if appearance::sidebar_action(ui, "RefreshCw", "Refresh board").clicked() {
                    *act = Some(SwarmAct::Refresh);
                }
                if appearance::sidebar_action(ui, "Copy", "Show agent skill command").clicked() {
                    *act = Some(SwarmAct::CopySkill);
                }
                if let Some(board) = &current {
                    paint_board_controls(ui, board, act);
                }
            });
        });
    }

    fn paint_swarm_body(&mut self, ui: &mut egui::Ui, act: &mut Option<SwarmAct>) {
        let Some(board) = self.current_swarm().cloned() else {
            ui.add_space(16.0);
            ui.weak("No swarm boards yet for this project.");
            ui.add_space(6.0);
            if ui.button("Start your first Agent Swarm…").clicked() {
                *act = Some(SwarmAct::OpenNewForm);
            }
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
        });
        ui.add_space(6.0);

        // Escalated owner decisions banner.
        paint_decisions_banner(ui, &board, &mut self.swarm.decision_drafts, act);

        // Quick-add task row.
        paint_quick_add(ui, &board, &mut self.swarm.quick_task, act);
        ui.add_space(8.0);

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

fn paint_board_controls(ui: &mut egui::Ui, board: &BoardSnapshot, act: &mut Option<SwarmAct>) {
    if board.status == RunnerStatus::Running {
        if appearance::sidebar_action(ui, "Square", "Stop swarm runner").clicked() {
            *act = Some(SwarmAct::Stop(board.dir.clone()));
        }
        let limit = board.config.max_workers;
        if appearance::sidebar_action(ui, "Plus", "Increase worker limit").clicked() && limit < 16 {
            *act = Some(SwarmAct::SetLimit(
                board.dir.clone(),
                limit.saturating_add(1),
            ));
        }
        let claimed = board
            .tasks
            .iter()
            .filter(|t| t.state == TaskState::Claimed)
            .count();
        ui.label(format!("Workers {claimed}/{limit}"));
        if appearance::sidebar_action(ui, "Minus", "Decrease worker limit").clicked() && limit > 1 {
            *act = Some(SwarmAct::SetLimit(
                board.dir.clone(),
                limit.saturating_sub(1),
            ));
        }
    } else if appearance::sidebar_action(ui, "Trash", "Remove stopped swarm board").clicked() {
        *act = Some(SwarmAct::Remove(board.config.id.clone()));
    }
}

fn paint_status_badge(ui: &mut egui::Ui, status: RunnerStatus) {
    let color = match status {
        RunnerStatus::Running => ui.visuals().selection.bg_fill,
        RunnerStatus::Stopped => ui.visuals().weak_text_color(),
        RunnerStatus::RunnerGone => ui.visuals().warn_fg_color,
    };
    egui::Frame::new()
        .fill(color.gamma_multiply(0.2))
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.colored_label(color, status.label());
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
    });
}

fn paint_columns(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    selected: Option<&str>,
    act: &mut Option<SwarmAct>,
) {
    let col_w = ((ui.available_width() - 32.0) / 5.0).max(150.0);
    egui::ScrollArea::horizontal()
        .id_salt("swarm-columns-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                for (state, title) in COLUMNS {
                    let items: Vec<&Task> =
                        board.tasks.iter().filter(|t| t.state == state).collect();
                    paint_column(
                        ui,
                        &ColumnInput {
                            width: col_w,
                            title,
                            items: &items,
                            selected,
                        },
                        act,
                    );
                }
            });
        });
}

struct ColumnInput<'a> {
    width: f32,
    title: &'a str,
    items: &'a [&'a Task],
    selected: Option<&'a str>,
}

fn paint_column(ui: &mut egui::Ui, col: &ColumnInput<'_>, act: &mut Option<SwarmAct>) {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(col.width);
            ui.set_min_height((ui.available_height() - 12.0).max(200.0));
            ui.horizontal(|ui| {
                ui.strong(col.title);
                ui.weak(format!("({})", col.items.len()));
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("swarm-col", col.title))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if col.items.is_empty() {
                        ui.weak("Empty");
                        return;
                    }
                    for task in col.items {
                        paint_task_card(ui, task, col.selected == Some(task.key.as_str()), act);
                        ui.add_space(6.0);
                    }
                });
        });
}

fn paint_task_card(ui: &mut egui::Ui, task: &Task, is_selected: bool, act: &mut Option<SwarmAct>) {
    let stroke = if is_selected {
        egui::Stroke::new(1.5, ui.visuals().selection.bg_fill)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    let resp = egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(&task.key);
                ui.weak(format!("[{}]", task.role));
                if task.channel != CHANNEL_WORK {
                    ui.colored_label(ui.visuals().warn_fg_color, &task.channel);
                }
            });
            let preview: String = task.brief.chars().take(90).collect();
            ui.small(preview);
            if !task.needs.is_empty() {
                ui.weak(format!("needs: {}", task.needs.join(", ")));
            }
            if let Some(actor) = &task.claimed_by {
                let lease = task
                    .lease_until
                    .map(|u| u.saturating_sub(terminator_core::now()))
                    .map_or_else(String::new, |s| format!(" · {s}s lease"));
                ui.weak(format!("{actor}{lease}"));
            }
            if let Some(reason) = &task.block_reason {
                let short: String = reason.chars().take(60).collect();
                ui.colored_label(ui.visuals().warn_fg_color, short);
            }
            if task.worktree_name.is_some() {
                ui.weak("worktree");
            }
        })
        .response
        .interact(egui::Sense::click());
    if resp.clicked() {
        *act = Some(SwarmAct::SelectTask(Some(task.key.clone())));
    }
}
