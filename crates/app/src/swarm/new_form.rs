//! New Swarm form inside the Agent Swarm Board tab.
use super::{NewSwarmDraft, SwarmAct};
use crate::appearance;
use eframe::egui;

pub(super) fn paint_new_form(
    ui: &mut egui::Ui,
    draft: &mut NewSwarmDraft,
    starting: bool,
    act: &mut Option<SwarmAct>,
) {
    let border = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(border)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
        .inner_margin(12)
        .show(ui, |ui| {
            ui.strong("Start a new Agent Swarm");
            ui.weak(
                "Uses your installed agent CLIs (claude, codex, opencode, etc.) on a shared local SQLite task board.",
            );
            ui.add_space(8.0);
            paint_form_fields(ui, draft);
            ui.add_space(10.0);
            appearance::footer_row(ui, |ui| {
                if ui.button("Cancel").clicked() {
                    *act = Some(SwarmAct::CloseNewForm);
                }
                let start_btn = ui.add_enabled(
                    !starting && !draft.goal.trim().is_empty() && !draft.worker.trim().is_empty(),
                    egui::Button::new(if starting {
                        "Starting…"
                    } else {
                        "Start Swarm"
                    }),
                );
                if start_btn.clicked() {
                    *act = Some(SwarmAct::StartSwarm);
                }
            });
        });
}

fn paint_form_fields(ui: &mut egui::Ui, draft: &mut NewSwarmDraft) {
    ui.label("Goal");
    ui.add(
        egui::TextEdit::multiline(&mut draft.goal)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text(
                "Describe the goal, constraints, and verification checks for the Lead agent…",
            ),
    );
    ui.add_space(6.0);
    egui::Grid::new("new-swarm-grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Board name");
            ui.add(
                appearance::singleline(&mut draft.name)
                    .desired_width(240.0)
                    .hint_text("Optional title"),
            );
            ui.end_row();

            ui.label("Lead agent CLI");
            ui.add(
                appearance::singleline(&mut draft.lead)
                    .desired_width(240.0)
                    .hint_text("claude (blank = manual lead)"),
            );
            ui.end_row();

            ui.label("Worker agent CLI");
            ui.add(
                appearance::singleline(&mut draft.worker)
                    .desired_width(240.0)
                    .hint_text("claude, codex, opencode…"),
            );
            ui.end_row();

            ui.label("Reviewer agent CLI");
            ui.add(
                appearance::singleline(&mut draft.reviewer)
                    .desired_width(240.0)
                    .hint_text("Optional (defaults to worker CLI)"),
            );
            ui.end_row();

            ui.label("Worker pool size");
            ui.horizontal(|ui| {
                if ui.small_button("−").clicked() && draft.workers > 1 {
                    draft.workers = draft.workers.saturating_sub(1);
                }
                ui.strong(draft.workers.to_string());
                if ui.small_button("+").clicked() && draft.workers < 16 {
                    draft.workers = draft.workers.saturating_add(1);
                }
                ui.add_space(12.0);
                ui.label("Lease (min)");
                if ui.small_button("−").clicked() && draft.lease_mins > 1 {
                    draft.lease_mins = draft.lease_mins.saturating_sub(1);
                }
                ui.strong(draft.lease_mins.to_string());
                if ui.small_button("+").clicked() && draft.lease_mins < 240 {
                    draft.lease_mins = draft.lease_mins.saturating_add(1);
                }
            });
            ui.end_row();

            ui.label("Isolation");
            ui.checkbox(
                &mut draft.auto_worktree,
                "Create an automatic Git worktree per claimed task",
            );
            ui.end_row();
        });
}
