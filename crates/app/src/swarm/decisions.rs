//! Smart owner decision parsing, recommendation chips, clickable option chips,
//! and the escalated owner-decisions banner for the Swarm Board.
use super::{DecideSource, SwarmAct, columns::paint_elided_lines};
use crate::appearance;
use eframe::egui;
use std::collections::HashMap;
use terminator_core::{
    appearance::AppearanceConfig,
    swarm::{
        BoardSnapshot, CHANNEL_DECISIONS, Task, TaskState,
        decision::{DecisionHints, parse_decision},
    },
};

/// Lines of a question in the banner; hover shows all of it.
const QUESTION_LINES: usize = 6;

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
                egui::RichText::new(format!("Recommended: {rec}"))
                    .small()
                    .strong()
                    .color(accent),
            )
            .fill(accent.gamma_multiply(0.14))
            .stroke(egui::Stroke::new(1.0, accent.gamma_multiply(0.55)))
            .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL));
            if ui
                .add(chip)
                .on_hover_text("Use recommended answer")
                .clicked()
            {
                rec.clone_into(draft);
            }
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

/// Paints the amber escalated-decisions banner when any `decisions` task is blocked.
pub(super) fn paint_decisions_banner(
    ui: &mut egui::Ui,
    (theme, board): (&AppearanceConfig, &BoardSnapshot),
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
    let warn = appearance::color(&theme.status_waiting);
    let _banner = egui::Frame::new()
        .fill(warn.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0, warn.gamma_multiply(0.75)))
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
        .inner_margin(10)
        .show(ui, |ui| {
            ui.colored_label(warn, format!("Owner decisions waiting ({})", open.len()));
            ui.set_width(ui.available_width());
            for task in open {
                ui.push_id(&task.key, |ui| {
                    paint_decision_row(ui, (theme, board, task), drafts, act);
                });
            }
        });
    #[cfg(feature = "test-support")]
    crate::diagnostics::record(ui.ctx(), "swarm-decisions", _banner.response.rect);
    ui.add_space(8.0);
}

fn paint_decision_row(
    ui: &mut egui::Ui,
    (theme, board, task): (&AppearanceConfig, &BoardSnapshot, &Task),
    drafts: &mut HashMap<String, String>,
    act: &mut Option<SwarmAct>,
) {
    ui.add_space(6.0);
    ui.strong(&task.key);
    // The recommendation has its own chip below.
    let question = task.block_reason.as_ref().unwrap_or(&task.brief);
    paint_elided_lines(ui, question, QUESTION_LINES, ui.visuals().text_color());
    let hints = decision_hints(task);
    let draft = drafts.entry(task.key.clone()).or_default();
    paint_decision_hints(ui, theme, &hints, draft);
    ui.add_space(4.0);
    let can_submit = !draft.trim().is_empty();
    ui.horizontal_wrapped(|ui| {
        let edit = ui.add(
            appearance::singleline(draft)
                .desired_width((ui.available_width() - 24.0).clamp(80.0, 320.0))
                .hint_text("Type or pick your decision…"),
        );
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let btn = ui
            .add_enabled_ui(can_submit, |ui| {
                appearance::primary_button(ui, "Approve & Resolve")
            })
            .inner;
        if can_submit && (btn.clicked() || enter) {
            *act = Some(SwarmAct::Decide(
                board.dir.clone(),
                task.key.clone(),
                DecideSource::Banner,
            ));
        }
    });
}
