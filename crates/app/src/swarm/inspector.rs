//! Right-side task thread inspector for the Swarm Board tab.
use super::{DecideSource, SwarmAct, decisions};
use crate::{agent_presence, appearance};
use eframe::egui;
use std::path::PathBuf;
use terminator_core::{
    appearance::AppearanceConfig,
    remote::agent::clean_text,
    swarm::{BoardSnapshot, CHANNEL_DECISIONS, Task, TaskMessage, TaskState, placement::RemoteRun},
};

pub(super) struct InspectorInput<'a> {
    pub(super) theme: &'a AppearanceConfig,
    pub(super) board: &'a BoardSnapshot,
    pub(super) task: &'a Task,
    pub(super) messages: &'a [TaskMessage],
}

/// Primary action for resolving or unblocking a blocked task from the inspector.
pub(super) fn unblock_action(dir: PathBuf, task: &Task) -> SwarmAct {
    if is_open_decision(task) {
        SwarmAct::Decide(dir, task.key.clone(), DecideSource::Inspector)
    } else {
        SwarmAct::UnblockTask(dir, task.key.clone())
    }
}

/// Button label for resolving or unblocking a blocked task from the inspector.
pub(super) fn unblock_button_label(task: &Task, held_remote: bool) -> &'static str {
    if is_open_decision(task) {
        "Approve & Resolve"
    } else if held_remote {
        "Run on this computer"
    } else {
        "Answer & Unblock"
    }
}

/// Human-readable message age (`12s ago`, `4m ago`, `2h ago`).
pub(super) fn format_message_age(created_at: u64, now: u64) -> String {
    format!("{} ago", agent_presence::short_age(created_at, now))
}

fn is_open_decision(task: &Task) -> bool {
    task.channel == CHANNEL_DECISIONS && task.state == TaskState::Blocked
}

pub(super) fn paint_inspector(
    ui: &mut egui::Ui,
    input: &InspectorInput<'_>,
    reply_draft: &mut String,
    act: &mut Option<SwarmAct>,
) {
    let (board, task, messages) = (input.board, input.task, input.messages);
    paint_inspector_header(ui, task, act);
    ui.add_space(4.0);
    paint_task_actions(ui, board, task, act);
    ui.separator();

    let hints = (task.state == TaskState::Blocked).then(|| decisions::decision_hints(task));
    let footer =
        appearance::PinnedFooter::new(ui, ui.scope_id().with(("swarm-composer", &task.key)));

    egui::ScrollArea::vertical()
        .id_salt(("swarm-inspector-scroll", &task.key))
        .max_height(footer.body_height(ui))
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            paint_task_details(ui, board, task);
            ui.separator();
            ui.strong(format!("Thread ({})", messages.len()));
            ui.add_space(4.0);
            for msg in messages {
                paint_message(ui, msg);
                ui.add_space(6.0);
            }
        });

    footer.show(ui, |ui| {
        ui.separator();
        paint_composer(ui, (input, hints.as_ref()), reply_draft, act);
    });
}

fn paint_inspector_header(ui: &mut egui::Ui, task: &Task, act: &mut Option<SwarmAct>) {
    ui.horizontal(|ui| {
        ui.strong(&task.key);
        ui.weak(format!("{} · {}", task.state.as_str(), task.role));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if appearance::sidebar_action(ui, "X", "Close thread").clicked() {
                *act = Some(SwarmAct::SelectTask(None));
            }
        });
    });
}

fn paint_task_details(ui: &mut egui::Ui, board: &BoardSnapshot, task: &Task) {
    ui.strong("Brief");
    ui.label(&task.brief);
    if !task.needs.is_empty() {
        ui.weak(format!("Depends on: {}", task.needs.join(", ")));
    }
    if let Some(wt) = &task.worktree_path {
        ui.weak(format!("Worktree: {}", wt.display()));
    }
    if let Some(run) = board
        .placements
        .get(&task.key)
        .and_then(|place| place.run.as_ref())
    {
        paint_remote_files(ui, run);
    }
    if let Some(note) = &task.result_note {
        ui.add_space(4.0);
        ui.weak(format!("Result: {note}"));
    }
}

fn paint_composer(
    ui: &mut egui::Ui,
    (input, hints): (
        &InspectorInput<'_>,
        Option<&terminator_core::swarm::decision::DecisionHints>,
    ),
    reply_draft: &mut String,
    act: &mut Option<SwarmAct>,
) {
    let (board, task) = (input.board, input.task);
    if let Some(hints) = hints
        && (hints.recommendation.is_some() || !hints.options.is_empty())
    {
        decisions::paint_decision_hints(ui, input.theme, hints, reply_draft);
        ui.add_space(4.0);
    }
    let edit = ui.add(
        egui::TextEdit::multiline(reply_draft)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text("Post an update or answer as owner… (Cmd+Enter to send)"),
    );
    let has_text = !reply_draft.trim().is_empty();
    let cmd_enter =
        edit.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
    if cmd_enter && has_text {
        *act = Some(if task.state == TaskState::Blocked {
            unblock_action(board.dir.clone(), task)
        } else {
            SwarmAct::PostComment(board.dir.clone(), task.key.clone())
        });
    }
    ui.add_space(4.0);
    paint_composer_footer(ui, (board, task), has_text, act);
}

fn paint_composer_footer(
    ui: &mut egui::Ui,
    (board, task): (&BoardSnapshot, &Task),
    has_text: bool,
    act: &mut Option<SwarmAct>,
) {
    let held_remote = board
        .placements
        .get(&task.key)
        .is_some_and(|place| place.held);
    appearance::footer_row(ui, |ui| {
        if task.state == TaskState::Blocked {
            let label = unblock_button_label(task, held_remote);
            let decision = is_open_decision(task);
            let enabled = !decision || has_text;
            let btn = ui
                .add_enabled_ui(enabled, |ui| {
                    if decision {
                        appearance::primary_button(ui, label)
                    } else {
                        appearance::secondary_button(ui, label)
                    }
                })
                .inner;
            let btn = if held_remote && !decision {
                btn.on_hover_text(
                    "The task starts again here, without the files on the other computer. Check that computer first.",
                )
            } else {
                btn
            };
            if btn.clicked() {
                *act = Some(unblock_action(board.dir.clone(), task));
            }
        }
        let post = ui
            .add_enabled_ui(has_text, |ui| appearance::secondary_button(ui, "Post"))
            .inner;
        #[cfg(feature = "test-support")]
        crate::diagnostics::record(ui.ctx(), "swarm-post", post.rect);
        if post.clicked() {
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
                let age = format_message_age(msg.created_at, terminator_core::now());
                ui.weak(age);
            });
            ui.label(&msg.body);
        });
}
