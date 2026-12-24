//! Objectives & Verification UI for flow runs.
//!
//! Objectives are separate from run status and are never a lifecycle source.
//! Shell command verification runs only on an explicit Verify click (off the
//! GUI thread via `terminator_core::flow::objectives::verify_objective`) or
//! automatically by the runner on an explicit Run.
use super::Run;
use super::panel::Act;
use super::status::Tone;
use crate::appearance;
use terminator_core::appearance::AppearanceConfig;
use terminator_core::flow::{ObjectiveRun, ObjectiveStatus};

/// Passed count and total count of objectives.
pub(crate) fn verified_counts(objectives: &[ObjectiveRun]) -> (usize, usize) {
    let passed = objectives
        .iter()
        .filter(|obj| obj.status == ObjectiveStatus::Passed)
        .count();
    (passed, objectives.len())
}

fn status_visual(
    status: ObjectiveStatus,
    theme: &AppearanceConfig,
) -> (&'static str, egui::Color32) {
    match status {
        ObjectiveStatus::Passed => ("CircleCheck", Tone::Done.color(theme)),
        ObjectiveStatus::Failed => ("CircleAlert", Tone::Failed.color(theme)),
        ObjectiveStatus::Pending => ("Circle", Tone::Dim.color(theme)),
    }
}

/// Framed "Objectives & Verification" card for the Run Page.
pub(super) fn objectives_card(
    ui: &mut egui::Ui,
    run: &Run,
    theme: &AppearanceConfig,
    act: &mut Option<Act>,
) {
    if run.state.objectives.is_empty() {
        return;
    }
    let (passed, total) = verified_counts(&run.state.objectives);
    egui::Frame::new()
        .fill(appearance::color(&theme.surface))
        .stroke(egui::Stroke::new(1.0, appearance::color(&theme.border)))
        .corner_radius(appearance::RADIUS_MEDIUM)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong("Objectives & Verification");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{passed} of {total} verified"))
                            .size(appearance::FONT_CAPTION)
                            .weak(),
                    );
                });
            });
            ui.add_space(6.0);
            for (index, obj) in run.state.objectives.iter().enumerate() {
                objective_row(ui, (run, index, obj), theme, act);
            }
        });
}

/// Compact collapsible "Objectives & Verification" section for the Flows sidebar.
pub(super) fn objectives_sidebar(
    ui: &mut egui::Ui,
    run: &Run,
    theme: &AppearanceConfig,
    act: &mut Option<Act>,
) {
    if run.state.objectives.is_empty() {
        return;
    }
    let (passed, total) = verified_counts(&run.state.objectives);
    let title = format!("Objectives & Verification ({passed} of {total} verified)");
    egui::CollapsingHeader::new(
        egui::RichText::new(title)
            .size(appearance::FONT_CAPTION)
            .weak(),
    )
    .id_salt(("flow-objectives", &run.dir))
    .default_open(true)
    .show(ui, |ui| {
        for (index, obj) in run.state.objectives.iter().enumerate() {
            objective_row(ui, (run, index, obj), theme, act);
        }
    });
}

fn objective_row(
    ui: &mut egui::Ui,
    (run, index, obj): (&Run, usize, &ObjectiveRun),
    theme: &AppearanceConfig,
    act: &mut Option<Act>,
) {
    let (icon, color) = status_visual(obj.status, theme);
    ui.horizontal_wrapped(|ui| {
        let size = egui::Vec2::splat(appearance::TOOLBAR_ICON);
        ui.add(
            egui::Image::new(crate::icons::source(icon))
                .tint(color)
                .fit_to_exact_size(size),
        );
        let ended = run.ended();
        if obj.manual {
            let mut checked = obj.status == ObjectiveStatus::Passed;
            let response = ui
                .add_enabled(ended, egui::Checkbox::new(&mut checked, &obj.label))
                .on_disabled_hover_text("Available after the run ends");
            if response.changed() {
                let manual_pass = checked.then_some(true);
                *act = Some(Act::VerifyObjective(run.dir.clone(), index, manual_pass));
            }
        } else {
            ui.label(&obj.label);
            if obj.command.is_some() {
                let button_label = if obj.status == ObjectiveStatus::Pending {
                    "Verify"
                } else {
                    "Re-verify"
                };
                let response = ui
                    .add_enabled(ended, egui::Button::new(button_label).small())
                    .on_hover_text("Run this verification command in the project folder")
                    .on_disabled_hover_text("Available after the run ends");
                if response.clicked() {
                    *act = Some(Act::VerifyObjective(run.dir.clone(), index, None));
                }
            }
        }
    });
    if let Some(cmd) = &obj.command {
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(cmd)
                        .size(appearance::FONT_CAPTION)
                        .monospace()
                        .weak(),
                )
                .truncate(),
            )
            .on_hover_text(cmd);
        });
    }
    if let Some(note) = &obj.note {
        let note_color = if obj.status == ObjectiveStatus::Failed {
            Tone::Failed.color(theme)
        } else {
            Tone::Dim.color(theme)
        };
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(note)
                        .size(appearance::FONT_CAPTION)
                        .color(note_color),
                )
                .truncate(),
            )
            .on_hover_text(note);
        });
    }
}

impl crate::App {
    pub(super) fn verify_flow_objective(
        &mut self,
        dir: std::path::PathBuf,
        index: usize,
        manual_pass: Option<bool>,
    ) {
        let Some(run) = self.flows.runs.iter().find(|run| run.dir == dir) else {
            self.error
                .set("Flow: project folder unavailable for objective verification");
            return;
        };
        let is_manual = run
            .state
            .objectives
            .get(index)
            .is_some_and(|obj| obj.manual);
        let root = self
            .state
            .projects
            .iter()
            .find(|project| project.id == run.state.project)
            .map(|project| project.path.clone());
        let root = if is_manual {
            root.unwrap_or_default()
        } else {
            let Some(root) = root else {
                self.error
                    .set("Flow: project folder unavailable for objective verification");
                return;
            };
            if self.lsp.trust_answer(&root) == Some(false) {
                self.error
                    .set("Project is marked not trusted; objective command not run.");
                return;
            }
            root
        };
        self.flow_act(move || {
            terminator_core::flow::objectives::verify_objective(&dir, &root, index, manual_pass)
                .map(|_| ())
        });
    }
}
