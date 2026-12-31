//! The items of a conversation: messages, thoughts, tool calls and notices.
use super::Patch;
use crate::appearance::{self, RADIUS_LARGE};
use crate::transcript::turns::{self, Colors};
use eframe::egui;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use terminator_core::chat::{ChatItem, ToolItem, ToolStatus};

/// Part of the column that a message of the user takes at most.
const USER_WIDTH: f32 = 0.8;
const USER_MARGIN: i8 = 14;
const GAP: f32 = 10.0;

/// An item, its patches, and its height the last time it was painted.
#[derive(Debug)]
pub(crate) struct Shown {
    item: ChatItem,
    patches: Vec<Patch>,
    /// Width and height.
    size: Option<egui::Vec2>,
}

impl Shown {
    pub(super) fn is_user(&self) -> bool {
        matches!(self.item, ChatItem::User(_))
    }
    pub(super) fn reply(&self) -> Option<&str> {
        if let ChatItem::Agent(s) = &self.item {
            Some(s)
        } else {
            None
        }
    }
    pub(super) fn new(item: ChatItem) -> Self {
        let patches = match &item {
            ChatItem::Tool(tool) => tool.diffs.iter().map(Patch::new).collect(),
            _ => Vec::new(),
        };
        Self {
            item,
            patches,
            size: None,
        }
    }

    /// The tab title that a message of the user gives.
    pub(super) fn title(&self) -> Option<String> {
        match &self.item {
            ChatItem::User(text) => Some(super::short_title(text)).filter(|t| !t.is_empty()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn item(&self) -> &ChatItem {
        &self.item
    }

    #[cfg(test)]
    pub(super) fn patches(&self) -> &[Patch] {
        &self.patches
    }
}

/// Paints the items on screen; the others only take their known height.
pub(super) fn show(
    ui: &mut egui::Ui,
    items: &mut [Shown],
    (cache, colors): (&mut CommonMarkCache, Colors),
) {
    let width = ui.available_width();
    for (index, shown) in items.iter_mut().enumerate() {
        if let Some(size) = shown.size.filter(|s| s.x == width) {
            let rect = egui::Rect::from_min_size(ui.next_widget_position(), size);
            if !ui.is_rect_visible(rect) {
                ui.allocate_space(size);
                continue;
            }
        }
        let response = ui
            .push_id(index, |ui| {
                ui.set_width(width);
                paint(ui, shown, (cache, colors));
            })
            .response;
        shown.size = Some(egui::vec2(width, response.rect.height()));
    }
}

fn paint(ui: &mut egui::Ui, shown: &Shown, (cache, colors): (&mut CommonMarkCache, Colors)) {
    match &shown.item {
        ChatItem::User(text) => user(ui, text),
        ChatItem::Agent(text) => {
            ui.add_space(6.0);
            ui.strong("Connor");
            ui.add_space(4.0);
            CommonMarkViewer::new().show(ui, cache, text);
            if appearance::sidebar_action(ui, "Copy", "Copy message").clicked() {
                ui.ctx().copy_text(text.clone());
            }
        }
        ChatItem::Thought(text) => {
            egui::CollapsingHeader::new(egui::RichText::new("Thinking").italics().weak())
                .id_salt("thought")
                .show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).weak()).selectable(true));
                });
        }
        ChatItem::Tool(item) => tool(ui, item, (&shown.patches, colors)),
        ChatItem::Notice { text, error } => {
            let text = egui::RichText::new(text);
            let text = if *error {
                text.color(colors.failed)
            } else {
                text.italics().weak()
            };
            ui.add(egui::Label::new(text).selectable(true));
        }
    }
    ui.add_space(GAP);
}

/// A message of the user: a bubble at the right edge, as wide as its text.
fn user(ui: &mut egui::Ui, text: &str) {
    let margin = f32::from(USER_MARGIN) * 2.0;
    let most = ui.available_width() * USER_WIDTH - margin;
    let galley = ui.painter().layout(
        text.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
        most,
    );
    // One point more, so rounding does not wrap the last word.
    let width = galley.size().x + 1.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(ui.available_width() - width - margin);
        egui::Frame::new()
            .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.35))
            .corner_radius(RADIUS_LARGE)
            .inner_margin(egui::Margin::same(USER_MARGIN))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add(egui::Label::new(text).selectable(true).wrap());
                });
            });
    });
}

/// One line per tool call; a click opens the input and the output. A file
/// change has its own line.
fn tool(ui: &mut egui::Ui, tool: &ToolItem, (patches, colors): (&[Patch], Colors)) {
    let mark = match tool.status {
        ToolStatus::Running => "…",
        ToolStatus::Done => "✓",
        ToolStatus::Failed => "✗",
    };
    let line = tool.title.lines().next().unwrap_or_default();
    let mut title = egui::RichText::new(format!("{mark} {line}")).monospace();
    if tool.status == ToolStatus::Failed {
        title = title.color(colors.failed);
    }
    egui::CollapsingHeader::new(title)
        .id_salt("tool")
        .show(ui, |ui| {
            if !tool.input.is_empty() {
                turns::block(ui, "Input", &tool.input);
            }
            if !tool.output.is_empty() {
                turns::block(ui, "Result", &tool.output);
            }
            if tool.input.is_empty() && tool.output.is_empty() {
                ui.weak("No text.");
            }
        });
    show_patches(ui, patches, colors);
}

pub(super) fn show_patches(ui: &mut egui::Ui, patches: &[Patch], colors: Colors) {
    for (index, patch) in patches.iter().enumerate() {
        ui.push_id(("patch", index), |ui| {
            turns::diff(ui, &patch.path, &patch.unified, colors);
        });
    }
}
