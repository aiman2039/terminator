//! Smart owner decision parsing, recommendation chips, clickable option chips,
//! and the escalated owner-decisions banner for the Swarm Board.
use super::SwarmAct;
use crate::appearance;
use eframe::egui;
use terminator_core::{
    appearance::AppearanceConfig,
    one_line,
    swarm::{
        BoardSnapshot, CHANNEL_DECISIONS, Task, TaskState,
        decision::{DecisionHints, parse_decision},
    },
};

/// Parses recommendation and option hints from a task's block reason and brief.
pub(super) fn decision_hints(task: &Task) -> DecisionHints {
    let mut texts: Vec<&str> = Vec::with_capacity(2);
    if let Some(reason) = task.block_reason.as_deref() {
        texts.push(reason);
    }
    texts.push(task.brief.as_str());
    parse_decision(&texts)
}

/// True when `option` matches the parsed recommendation (ASCII case-insensitive).
pub(super) fn option_is_recommended(option: &str, recommendation: Option<&str>) -> bool {
    recommendation.is_some_and(|rec| rec.trim().eq_ignore_ascii_case(option.trim()))
}

/// Paints the highlighted recommendation chip and clickable option chips,
/// populating `draft` when the user clicks one.
pub(super) fn paint_decision_hints(
    ui: &mut egui::Ui,
    theme: &AppearanceConfig,
    hints: &DecisionHints,
    draft: &mut String,
) {
    let accent = appearance::color(&theme.accent);
    if let Some(rec) = &hints.recommendation {
        ui.horizontal_wrapped(|ui| {
            let chip = egui::Button::new(
                egui::RichText::new("★ Use recommended")
                    .small()
                    .strong()
                    .color(accent),
            )
            .fill(accent.gamma_multiply(0.14))
            .stroke(egui::Stroke::new(1.0, accent.gamma_multiply(0.55)))
            .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL));
            if ui
                .add(chip)
                .on_hover_text(format!("Use recommended answer:\n{rec}"))
                .clicked()
            {
                rec.clone_into(draft);
            }
            let text = ui.add(
                egui::Label::new(egui::RichText::new(one_line(rec)).small().weak()).truncate(),
            );
            text.on_hover_text(format!("Recommended: {rec}"));
        });
    }
    if hints.options.is_empty() {
        return;
    }
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        for opt in &hints.options {
            paint_option_chip(ui, accent, (opt, hints.recommendation.as_deref()), draft);
        }
    });
}

fn paint_option_chip(
    ui: &mut egui::Ui,
    accent: egui::Color32,
    (opt, recommendation): (&str, Option<&str>),
    draft: &mut String,
) {
    let is_rec = option_is_recommended(opt, recommendation);
    let is_selected = draft.trim().eq_ignore_ascii_case(opt.trim());
    let (fill, stroke, text_color) = if is_selected {
        (
            accent.gamma_multiply(0.24),
            egui::Stroke::new(1.5, accent),
            ui.visuals().strong_text_color(),
        )
    } else if is_rec {
        (
            accent.gamma_multiply(0.12),
            egui::Stroke::new(1.0, accent.gamma_multiply(0.65)),
            accent,
        )
    } else {
        (
            ui.visuals().faint_bg_color,
            ui.visuals().widgets.noninteractive.bg_stroke,
            ui.visuals().text_color(),
        )
    };
    let label = if is_rec {
        format!("★ {opt}")
    } else {
        opt.to_owned()
    };
    let btn = egui::Button::new(egui::RichText::new(label).small().color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL));
    if ui.add(btn).clicked() {
        opt.clone_into(draft);
    }
}

/// Paints compact rows for blocked `decisions` tasks. A click selects the
/// task and its thread, where the full question and answer composer live.
pub(super) fn paint_decisions_banner(
    ui: &mut egui::Ui,
    (theme, board): (&AppearanceConfig, &BoardSnapshot),
    act: &mut Option<SwarmAct>,
) {
    let open: Vec<&Task> = board
        .tasks
        .iter()
        .filter(|t| {
            t.channel == CHANNEL_DECISIONS
                && t.state == TaskState::Blocked
                && !super::inspector::is_paused(t)
        })
        .collect();
    if open.is_empty() {
        return;
    }
    let warn = appearance::color(&theme.status_waiting);
    let _banner = egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
        .inner_margin(8)
        .show(ui, |ui| {
            if open.len() > 1 {
                ui.weak(format!("{} decisions waiting", open.len()));
                ui.add_space(2.0);
            }
            for (index, task) in open.iter().enumerate() {
                if index > 0 {
                    ui.add_space(3.0);
                }
                ui.push_id(&task.key, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(warn, "●");
                        ui.strong(&task.key);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let review = ui
                                .small_button("Review")
                                .on_hover_text("Open this decision in the task thread");
                            let question = task.block_reason.as_deref().unwrap_or(&task.brief);
                            let text = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(one_line(question)).small().weak(),
                                )
                                .truncate(),
                            );
                            text.on_hover_text(question);
                            if review.clicked() {
                                *act = Some(SwarmAct::SelectTask(Some(task.key.clone())));
                            }
                        });
                    });
                });
            }
        });
    #[cfg(feature = "test-support")]
    crate::diagnostics::record(ui.ctx(), "swarm-decisions", _banner.response.rect);
    ui.add_space(8.0);
}
