//! Right-side task thread inspector for the Swarm Board tab.
use super::SwarmAct;
use crate::appearance;
use eframe::egui;
use terminator_core::{
    remote::agent::clean_text,
    swarm::{BoardSnapshot, Task, TaskMessage, TaskState, placement::RemoteRun},
};

pub(super) struct InspectorInput<'a> {
    pub(super) board: &'a BoardSnapshot,
    pub(super) task: &'a Task,
    pub(super) messages: &'a [TaskMessage],
}

pub(super) fn paint_inspector(
    ui: &mut egui::Ui,
    input: &InspectorInput<'_>,
    reply_draft: &mut String,
    act: &mut Option<SwarmAct>,
) {
    let (board, task, messages) = (input.board, input.task, input.messages);
    ui.horizontal(|ui| {
        ui.strong(&task.key);
        ui.weak(format!("{} · {}", task.state.as_str(), task.role));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if appearance::sidebar_action(ui, "X", "Close thread").clicked() {
                *act = Some(SwarmAct::SelectTask(None));
            }
        });
    });
    ui.add_space(4.0);
    paint_task_actions(ui, board, task, act);
    ui.separator();

    ui.strong("Brief");
    ui.label(&task.brief);
    if !task.needs.is_empty() {
        ui.weak(format!("Depends on: {}", task.needs.join(", ")));
    }
    if let Some(wt) = &task.worktree_path {
        ui.weak(format!("Worktree: {}", wt.display()));
    }
    let place = board.placements.get(&task.key);
    if let Some(run) = place.and_then(|place| place.run.as_ref()) {
        paint_remote_files(ui, run);
    }
    if let Some(note) = &task.result_note {
        ui.add_space(4.0);
        ui.weak(format!("Result: {note}"));
    }
    ui.separator();

    ui.strong(format!("Thread ({})", messages.len()));
    let composer_h = 84.0;
    let thread_h = (ui.available_height() - composer_h).max(120.0);
    egui::ScrollArea::vertical()
        .id_salt(("swarm-thread", &task.key))
        .max_height(thread_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for msg in messages {
                paint_message(ui, msg);
                ui.add_space(6.0);
            }
        });

    ui.separator();
    ui.add(
        egui::TextEdit::multiline(reply_draft)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("Post an update or answer as owner…"),
    );
    ui.add_space(4.0);
    appearance::footer_row(ui, |ui| {
        if task.state == TaskState::Blocked {
            let unblock = if place.is_some_and(|place| place.held) {
                ui.button("Run on this computer").on_hover_text(
                    "The task starts again here, without the files on the other computer. Check that computer first.",
                )
            } else {
                ui.button("Answer & Unblock")
            };
            if unblock.clicked() {
                *act = Some(SwarmAct::UnblockTask(board.dir.clone(), task.key.clone()));
            }
        }
        if ui.button("Post").clicked() {
            *act = Some(SwarmAct::PostComment(board.dir.clone(), task.key.clone()));
        }
    });
}

/// Where the work of a remote agent is. Nothing is fetched or merged.
fn paint_remote_files(ui: &mut egui::Ui, run: &RemoteRun) {
    let target = &run.worker.target;
    ui.weak(format!("Computer: {}", run.worker.name));
    ui.weak(format!("Folder: {}", clean_text(&target.folder, 512).0));
    ui.weak(format!("Branch: {}", target.branch()));
    if !run.commit.is_empty() {
        ui.weak(format!("Commit: {:.12}", run.commit));
    }
    if run.dirty == Some(true) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            "The agent left changes that are not in a commit.",
        );
    }
}

fn paint_task_actions(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    task: &Task,
    act: &mut Option<SwarmAct>,
) {
    ui.horizontal_wrapped(|ui| {
        if let Some(sid) = &task.session_id {
            if ui.small_button("Terminal").clicked() {
                *act = Some(SwarmAct::FocusSession(sid.clone()));
            }
            if ui.small_button("Peek").clicked() {
                *act = Some(SwarmAct::PeekSession(sid.clone()));
            }
        }
        if let Some(wt) = &task.worktree_path
            && ui.small_button("Diff").clicked()
        {
            *act = Some(SwarmAct::OpenWorktreeDiff(wt.clone()));
        }
        if task.state == TaskState::Failed && ui.small_button("Retry / Reopen").clicked() {
            *act = Some(SwarmAct::ReopenTask(board.dir.clone(), task.key.clone()));
        }
    });
}

fn paint_message(ui: &mut egui::Ui, msg: &TaskMessage) {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(6)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(&msg.author);
                let age = terminator_core::now().saturating_sub(msg.created_at);
                ui.weak(format!("{age}s ago"));
            });
            ui.label(&msg.body);
        });
}
