//! Rows of the Swarm Board's summary card: progress, goal, and the quick
//! task fields below it.
use super::columns::{paint_elided_lines, state_color};
use super::{QuickTaskDraft, SwarmAct};
use crate::*;
use terminator_core::swarm::{BoardSnapshot, TaskState};

/// Lines of the goal on the card; hover shows all of it.
const GOAL_LINES: usize = 1;

/// Task counts, the quick actions, and the segmented bar. `adding`: the
/// quick task fields show.
pub(super) fn paint_progress_row(
    ui: &mut egui::Ui,
    (theme, board): (&AppearanceConfig, &BoardSnapshot),
    adding: &mut bool,
    act: &mut Option<SwarmAct>,
) {
    let total = board.tasks.len();
    let count = |state| board.tasks.iter().filter(|t| t.state == state).count();
    let done = count(TaskState::Done);
    let claimed = count(TaskState::Claimed);
    let blocked = count(TaskState::Blocked);
    let failed = count(TaskState::Failed);
    let ready = count(TaskState::Ready);

    let wide = ui.available_width() >= 620.0;
    let paint_counts = |ui: &mut egui::Ui| {
        ui.label(egui::RichText::new(format!("{done}/{total}")).strong());
        ui.weak("done");
        ui.weak(format!("· {claimed} active"));
        ui.weak(format!("· {blocked} blocked"));
        if failed > 0 {
            ui.colored_label(ui.visuals().error_fg_color, format!("· {failed} failed"));
        }
    };
    let mut paint_actions = |ui: &mut egui::Ui| {
        if failed > 0
            && ui
                .small_button(format!("Retry {failed} failed"))
                .on_hover_text("Return every failed task to Ready")
                .clicked()
        {
            let keys = board
                .tasks
                .iter()
                .filter(|t| t.state == TaskState::Failed)
                .map(|t| t.key.clone())
                .collect();
            *act = Some(SwarmAct::RetryFailed(board.dir.clone(), keys));
        }
        if let Some(lead_sid) = &board.config.lead_session
            && ui.small_button("Lead terminal").clicked()
        {
            *act = Some(SwarmAct::FocusSession(lead_sid.clone()));
        }
        // The lead plans tasks; adding one by hand is the exception.
        if !*adding && ui.small_button("+ Task").clicked() {
            *adding = true;
        }
    };
    if wide {
        ui.horizontal(|ui| {
            paint_counts(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                paint_actions(ui);
            });
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            paint_counts(ui);
            paint_actions(ui);
        });
    }
    ui.add_space(4.0);
    paint_bar(
        ui,
        [
            (done, state_color(theme, TaskState::Done)),
            (claimed, state_color(theme, TaskState::Claimed)),
            (blocked, state_color(theme, TaskState::Blocked)),
            (failed, state_color(theme, TaskState::Failed)),
            (
                ready,
                state_color(theme, TaskState::Ready).gamma_multiply(0.45),
            ),
        ],
        total,
    );
}

/// The segmented bar: one part per task state, as wide as its share of `total`.
fn paint_bar(ui: &mut egui::Ui, segments: [(usize, egui::Color32); 5], total: usize) {
    let bar_h = 4.0;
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

pub(super) fn paint_goal(ui: &mut egui::Ui, board: &BoardSnapshot) {
    let goal = format!("Goal: {}", board.config.goal);
    paint_elided_lines(ui, &goal, GOAL_LINES, ui.visuals().weak_text_color());
}

pub(super) fn paint_quick_add(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    draft: &mut QuickTaskDraft,
    act: &mut Option<SwarmAct>,
) {
    if draft.role.is_empty() {
        "worker".clone_into(&mut draft.role);
    }
    ui.horizontal_wrapped(|ui| {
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
