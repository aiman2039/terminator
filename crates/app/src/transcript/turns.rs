//! One transcript turn: user prompts and agent text (markdown) with Copy,
//! tool calls and diffs as one collapsed line that opens on a click,
//! thinking only when Show thinking is on. Copy writes to the clipboard
//! only.
use super::TranscriptView;
use crate::*;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use terminator_core::agents::transcript::{Tool, Turn};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Colors {
    pub(crate) added: egui::Color32,
    pub(crate) deleted: egui::Color32,
    pub(crate) failed: egui::Color32,
}

pub(super) fn show(ui: &mut egui::Ui, view: &mut TranscriptView, colors: Colors) {
    let agent = view.source.as_ref().map_or("Agent", |(agent, _)| {
        terminator_core::agents::display_name(agent.kind())
    });
    for (index, turn) in view.turns.iter().enumerate() {
        ui.push_id(index, |ui| match turn {
            Turn::User(text) => message(ui, "You", text, None),
            Turn::Assistant(text) => message(ui, agent, text, Some(&mut view.cache)),
            Turn::Thinking(text) if view.show_thinking => {
                ui.collapsing(egui::RichText::new("Thinking").italics().weak(), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).weak()).selectable(true));
                });
            }
            Turn::Thinking(_) => {}
            Turn::Tool(tool) => tool_line(ui, tool, colors),
            Turn::Diff { path, unified } => diff(ui, path, unified, colors),
            Turn::Notice(text) => {
                ui.label(egui::RichText::new(text).italics().weak());
            }
        });
        ui.add_space(4.0);
    }
}

/// A prompt or agent text with a Copy button. `cache` renders markdown.
fn message(ui: &mut egui::Ui, who: &str, text: &str, cache: Option<&mut CommonMarkCache>) {
    ui.horizontal(|ui| {
        ui.strong(who);
        if appearance::sidebar_action(ui, "Copy", "Copy message").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
    match cache {
        Some(cache) => {
            CommonMarkViewer::new().show(ui, cache, text);
        }
        None => {
            ui.add(egui::Label::new(text).selectable(true));
        }
    }
}

/// One line `name  summary`; a click opens the input and the result.
fn tool_line(ui: &mut egui::Ui, tool: &Tool, colors: Colors) {
    let mark = match (&tool.result_preview, tool.error) {
        (None, _) => "…",
        (Some(_), true) => "✗",
        (Some(_), false) => "✓",
    };
    let mut title =
        egui::RichText::new(format!("{mark} {}  {}", tool.name, tool.summary)).monospace();
    if tool.error {
        title = title.color(colors.failed);
    }
    egui::CollapsingHeader::new(title)
        .id_salt("tool")
        .default_open(false)
        .show(ui, |ui| {
            block(ui, "Input", &tool.input_preview);
            match &tool.result_preview {
                Some(result) => block(ui, "Result", result),
                None => {
                    ui.weak("No result yet.");
                }
            }
        });
}

pub(crate) fn block(ui: &mut egui::Ui, label: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.weak(label);
        if appearance::sidebar_action(ui, "Copy", "Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
    ui.add(egui::Label::new(egui::RichText::new(text).monospace()).selectable(true));
}

/// A patch: one line with the path; a click opens the colored lines.
pub(crate) fn diff(ui: &mut egui::Ui, path: &str, unified: &str, colors: Colors) {
    let title = egui::RichText::new(format!("± {path}")).monospace();
    egui::CollapsingHeader::new(title)
        .id_salt("diff")
        .default_open(false)
        .show(ui, |ui| {
            if appearance::sidebar_action(ui, "Copy", "Copy patch").clicked() {
                ui.ctx().copy_text(unified.to_owned());
            }
            for line in unified.lines() {
                let text = egui::RichText::new(line).monospace();
                let text = if line.starts_with('+') {
                    text.color(colors.added)
                } else if line.starts_with('-') {
                    text.color(colors.deleted)
                } else {
                    text
                };
                ui.add(egui::Label::new(text).selectable(true));
            }
        });
}
