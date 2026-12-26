//! New Swarm form inside the Agent Swarm Board tab (`appearance::center_card`).
use super::{NewSwarmDraft, SwarmAct, computers};
use crate::agent_launch::{AgentChoice, ReportedModels};
use crate::appearance;
use crate::remote::hosts_ui::WorkerHost;
use eframe::egui;
use terminator_core::appearance::AppearanceConfig;

/// Widest and narrowest Agent and Model lists.
const LIST_WIDTH: (f32, f32) = (240.0, 120.0);
/// The role and Where columns, with the gaps.
const OTHER_COLUMNS: f32 = 250.0;

pub(super) struct FormInput<'a> {
    pub(super) theme: &'a AppearanceConfig,
    pub(super) starting: bool,
    pub(super) models: &'a ReportedModels,
    /// `None`: no remote agents with this session service.
    pub(super) hosts: Option<&'a [WorkerHost]>,
}

/// Paints the New Swarm form inside `appearance::center_card`: scrollable body,
/// margin click or Esc dismisses it.
pub(super) fn paint_new_form(
    ui: &mut egui::Ui,
    draft: &mut NewSwarmDraft,
    input: &FormInput<'_>,
    act: &mut Option<SwarmAct>,
) {
    let style = appearance::CenterCardStyle::new(input.theme);
    let ((), dismissed) = appearance::center_card(ui, style, |ui| {
        paint_form_card(ui, draft, input, act);
    });
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if (dismissed || esc) && act.is_none() {
        *act = Some(SwarmAct::CloseNewForm);
    }
}

fn paint_form_card(
    ui: &mut egui::Ui,
    draft: &mut NewSwarmDraft,
    input: &FormInput<'_>,
    act: &mut Option<SwarmAct>,
) {
    ui.horizontal(|ui| {
        ui.heading("Start a new Agent Swarm");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if appearance::sidebar_action(ui, "X", "Close").clicked() {
                *act = Some(SwarmAct::CloseNewForm);
            }
        });
    });
    ui.weak(
        "Uses your installed agent CLIs (claude, codex, opencode, etc.) on a shared local SQLite task board.",
    );
    ui.add_space(8.0);
    let footer = appearance::PinnedFooter::new(ui, ui.scope_id().with("new-swarm-footer"));
    egui::ScrollArea::vertical()
        .id_salt("new-swarm-form-scroll")
        .max_height(footer.body_height(ui))
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            paint_form_fields(ui, draft, input.models);
            ui.add_space(8.0);
            computers::paint(ui, draft, input.hosts, act);
        });
    footer.show(ui, |ui| {
        ui.separator();
        paint_form_footer(ui, draft, input, act);
    });
}

fn paint_form_footer(
    ui: &mut egui::Ui,
    draft: &NewSwarmDraft,
    input: &FormInput<'_>,
    act: &mut Option<SwarmAct>,
) {
    let picked = computers::picked(input.hosts.unwrap_or_default(), &draft.remote);
    let can_start = !input.starting
        && picked.is_ok()
        && !draft.goal.trim().is_empty()
        && !draft.worker.trim().is_empty();
    appearance::footer_row(ui, |ui| {
        let label = if input.starting {
            "Starting…"
        } else {
            "Start Swarm"
        };
        let start_btn = ui
            .add_enabled_ui(can_start, |ui| appearance::primary_button(ui, label))
            .inner;
        let start_btn = match &picked {
            Ok(_) => start_btn,
            Err(problem) => start_btn.on_disabled_hover_text(problem),
        };
        #[cfg(feature = "test-support")]
        crate::diagnostics::record(ui.ctx(), "swarm-start", start_btn.rect);
        if start_btn.clicked() {
            *act = Some(SwarmAct::StartSwarm);
        }
        if appearance::secondary_button(ui, "Cancel").clicked() {
            *act = Some(SwarmAct::CloseNewForm);
        }
        let total = computers::total(draft);
        ui.weak(format!(
            "{total} {}",
            if total == 1 { "worker" } else { "workers" }
        ));
    });
}

/// The lists of one role: its agent, then its model or custom command.
struct RoleLists<'a> {
    models: &'a ReportedModels,
    width: f32,
    /// Narrow pane: the lists of a role are below its name.
    stacked: bool,
}

/// One role. In a wide pane it is a grid row.
fn role_row(
    ui: &mut egui::Ui,
    (label, blank, place): (&str, Option<&str>, &str),
    command: &mut String,
    lists: &RoleLists<'_>,
) {
    let choice = AgentChoice {
        id: egui::Id::unique(("new-swarm-agent", label)),
        blank,
        width: lists.width,
        reported: lists.models,
    };
    if lists.stacked {
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            ui.weak(place);
        });
    } else {
        ui.label(label);
    }
    choice.agent_list(ui, command);
    if choice.is_custom(ui, command) {
        ui.add(
            appearance::singleline(command)
                .desired_width(lists.width)
                .hint_text("Agent command"),
        );
    } else if choice.has_models(ui, command) {
        choice.model_list(ui, command);
    } else if !lists.stacked {
        // An empty cell keeps Where in its own column.
        ui.label("");
    }
    if lists.stacked {
        ui.add_space(6.0);
    } else {
        ui.weak(place);
        ui.end_row();
    }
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
    ui.label("Board name");
    ui.add(
        appearance::singleline(&mut draft.name)
            .desired_width(ui.available_width().min(LIST_WIDTH.0))
            .hint_text("Optional title"),
    );
    ui.add_space(6.0);
    let (widest, narrowest) = LIST_WIDTH;
    let free = (ui.available_width() - OTHER_COLUMNS) / 2.0;
    let stacked = free < narrowest;
    let width = if stacked {
        ui.available_width().min(widest)
    } else {
        free.min(widest)
    };
    let lists = RoleLists {
        models,
        width,
        stacked,
    };
    if stacked {
        paint_roles(ui, draft, &lists);
    } else {
        egui::Grid::new("new-swarm-grid")
            .num_columns(4)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("");
                ui.weak("Agent");
                ui.weak("Model");
                ui.weak("Where");
                ui.end_row();
                paint_roles(ui, draft, &lists);
            });
    }
    ui.add_space(6.0);
    paint_run_options(ui, draft);
}

fn paint_roles(ui: &mut egui::Ui, draft: &mut NewSwarmDraft, lists: &RoleLists<'_>) {
    let lead = ("Lead", Some("None (you run the lead)"), "This computer");
    role_row(ui, lead, &mut draft.lead, lists);
    let place = computers::computers(draft);
    role_row(ui, ("Workers", None, &place), &mut draft.worker, lists);
    let place = if draft.remote.values().any(|count| *count > 0) {
        "Where the change is"
    } else {
        "This computer"
    };
    let reviewer = ("Reviewer", Some("Same as the workers"), place);
    role_row(ui, reviewer, &mut draft.reviewer, lists);
}

/// The lease and the worktrees. Not in the roles' grid: the long text would
/// push its Model column away.
fn paint_run_options(ui: &mut egui::Ui, draft: &mut NewSwarmDraft) {
    ui.horizontal(|ui| {
        ui.label("Lease (min)")
            .on_hover_text("A task goes back to Ready when its worker is silent this long");
        if ui.small_button("−").clicked() && draft.lease_mins > 1 {
            draft.lease_mins = draft.lease_mins.saturating_sub(1);
        }
        ui.strong(draft.lease_mins.to_string());
        if ui.small_button("+").clicked() && draft.lease_mins < 240 {
            draft.lease_mins = draft.lease_mins.saturating_add(1);
        }
    });
    ui.checkbox(&mut draft.auto_worktree, "A Git worktree for each task");
}
