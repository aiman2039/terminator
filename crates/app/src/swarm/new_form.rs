//! New Swarm form inside the Agent Swarm Board tab.
use super::{NewSwarmDraft, SwarmAct, computers};
use crate::agent_launch::{AgentChoice, ReportedModels};
use crate::appearance;
use crate::remote::hosts_ui::WorkerHost;
use eframe::egui;

const LIST_WIDTH: f32 = 240.0;

pub(super) struct FormInput<'a> {
    pub(super) starting: bool,
    pub(super) models: &'a ReportedModels,
    /// `None`: no remote agents with this session service.
    pub(super) hosts: Option<&'a [WorkerHost]>,
}

pub(super) fn paint_new_form(
    ui: &mut egui::Ui,
    draft: &mut NewSwarmDraft,
    input: &FormInput<'_>,
    act: &mut Option<SwarmAct>,
) {
    let starting = input.starting;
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
            paint_form_fields(ui, draft, input.models);
            ui.add_space(8.0);
            computers::paint(ui, draft, input.hosts, act);
            ui.add_space(10.0);
            let picked = computers::picked(input.hosts.unwrap_or_default(), &draft.remote);
            appearance::footer_row(ui, |ui| {
                let total = computers::total(draft);
                ui.weak(format!("{total} {}", if total == 1 { "worker" } else { "workers" }));
                if ui.button("Cancel").clicked() {
                    *act = Some(SwarmAct::CloseNewForm);
                }
                let start_btn = ui.add_enabled(
                    !starting
                        && picked.is_ok()
                        && !draft.goal.trim().is_empty()
                        && !draft.worker.trim().is_empty(),
                    egui::Button::new(if starting {
                        "Starting…"
                    } else {
                        "Start Swarm"
                    }),
                );
                let start_btn = match &picked {
                    Ok(_) => start_btn,
                    Err(problem) => start_btn.on_disabled_hover_text(problem),
                };
                if start_btn.clicked() {
                    *act = Some(SwarmAct::StartSwarm);
                }
            });
        });
}

/// One role: its Agent list, then its Model list or its custom command.
fn role_row(
    ui: &mut egui::Ui,
    (label, blank, place): (&str, Option<&str>, &str),
    command: &mut String,
    models: &ReportedModels,
) {
    let choice = AgentChoice {
        id: egui::Id::unique(("new-swarm-agent", label)),
        blank,
        width: LIST_WIDTH,
        reported: models,
    };
    ui.label(label);
    choice.agent_list(ui, command);
    if choice.is_custom(ui, command) {
        ui.add(
            appearance::singleline(command)
                .desired_width(LIST_WIDTH)
                .hint_text("Agent command"),
        );
    } else if choice.has_models(ui, command) {
        choice.model_list(ui, command);
    } else {
        // An empty cell keeps Where in its own column.
        ui.label("");
    }
    ui.weak(place);
    ui.end_row();
}

fn paint_form_fields(ui: &mut egui::Ui, draft: &mut NewSwarmDraft, models: &ReportedModels) {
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
        .num_columns(4)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Board name");
            ui.add(
                appearance::singleline(&mut draft.name)
                    .desired_width(240.0)
                    .hint_text("Optional title"),
            );
            ui.end_row();

            ui.label("");
            ui.weak("Agent");
            ui.weak("Model");
            ui.weak("Where");
            ui.end_row();
            let lead = ("Lead", Some("None (you run the lead)"), "This computer");
            role_row(ui, lead, &mut draft.lead, models);
            let place = computers::computers(draft);
            role_row(ui, ("Workers", None, &place), &mut draft.worker, models);
            let place = if draft.remote.values().any(|count| *count > 0) {
                "Where the change is"
            } else {
                "This computer"
            };
            let reviewer = ("Reviewer", Some("Same as the workers"), place);
            role_row(ui, reviewer, &mut draft.reviewer, models);

            ui.label("Lease (min)");
            ui.horizontal(|ui| {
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
