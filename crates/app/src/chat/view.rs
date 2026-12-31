//! Chat title, conversation and composer with model selection.
use super::{Chat, items};
use crate::App;
use crate::appearance::{self, RADIUS_LARGE};
use crate::transcript::turns::Colors;
use eframe::egui;
use terminator_core::chat::{ChatRequest, ChatStatus};

/// The widest column of text that is easy to read.
const COLUMN: f32 = 710.0;
const MARGIN: f32 = 16.0;
/// Rows of the message field: at rest, and before it scrolls.
const ROWS: usize = 2;
const FIELD_HEIGHT: f32 = 180.0;
/// Longest detail of a permission before it scrolls.
const DETAIL_HEIGHT: f32 = 220.0;

/// What the user asked for this frame.
enum Act {
    Reader(egui::Response),
    None,
    Focus,
    Send,
    Stop,
    Start { trust: bool },
    Model(String),
    Answer(u64, String),
}

/// The message field's ID, so tests find it.
pub(super) fn text_id(chat: &str) -> egui::Id {
    egui::Id::unique(("chat-text", chat))
}

impl App {
    pub(crate) fn chat_view(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        (project, thread): (&str, Option<&str>),
    ) {
        if !self.chat_supported() {
            ui.centered_and_justified(|ui| {
                ui.weak("Restart the session service to use chat.");
            });
            return;
        }
        let colors = Colors {
            added: appearance::color(&self.theme.git_added),
            deleted: appearance::color(&self.theme.git_deleted),
            failed: appearance::color(&self.theme.status_failed),
        };
        let chat = self.shown_chat(id, (project, thread));
        if !chat.opened {
            self.start_chat(id, false);
        }
        if self.reader_body(ui, id, false) {
            return;
        }
        let Some(chat) = self.chat.chats.get_mut(id) else {
            return;
        };
        let focused = self.chat.focus_tab.as_deref() == Some(id);
        let act = chat_ui(ui, id, (chat, colors), focused);
        self.apply_chat_act(id, act);
    }

    fn apply_chat_act(&mut self, id: &str, act: Act) {
        let Some(chat) = self.chat.chats.get_mut(id) else {
            return;
        };
        let name = id.to_owned();
        let request = match act {
            Act::None => return,
            Act::Reader(response) => {
                self.reader_button(response, id, false);
                return;
            }
            Act::Focus => {
                self.chat.focus_tab = (self.chat.focus_tab.as_deref() != Some(id)).then_some(name);
                return;
            }
            Act::Start { trust } => {
                self.start_chat(id, trust);
                return;
            }
            Act::Send => {
                chat.sending = true;
                chat.error = None;
                ChatRequest::Send {
                    chat: name,
                    text: chat.draft.clone(),
                }
            }
            Act::Stop => ChatRequest::Cancel { chat: name },
            Act::Model(value) => ChatRequest::Model { chat: name, value },
            Act::Answer(permission, option) => {
                chat.answered = Some(permission);
                ChatRequest::Answer {
                    chat: name,
                    permission,
                    option: Some(option),
                }
            }
        };
        self.send_chat(id, request);
    }
}

fn chat_ui(ui: &mut egui::Ui, id: &str, (chat, colors): (&mut Chat, Colors), focused: bool) -> Act {
    let mut act = Act::None;
    egui::Panel::top(egui::Id::unique(("chat-top", id)))
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    let title = if chat.title.is_empty() {
                        "New chat"
                    } else {
                        &chat.title
                    };
                    ui.horizontal(|ui| {
                        act = Act::Reader(appearance::sidebar_action(
                            ui,
                            "BookOpen",
                            "Reader mode · Right-click for settings",
                        ));
                        let (icon, tip) = if focused {
                            ("Minimize2", "Restore sidebars")
                        } else {
                            ("Maximize2", "Toggle sidebars")
                        };
                        if appearance::sidebar_action(ui, icon, tip).clicked() {
                            act = Act::Focus;
                        }
                        ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
                    });
                });
            ui.separator();
        });
    egui::Panel::bottom(egui::Id::unique(("chat-bottom", id)))
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            column(ui, |ui| {
                ui.add_space(MARGIN);
                card(ui, (chat, colors), &mut act);
                composer(ui, (id, chat), &mut act);
                ui.add_space(MARGIN);
            });
        });
    egui::ScrollArea::vertical()
        .id_salt(("chat-items", id))
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            column(ui, |ui| {
                if chat.items.is_empty() && chat.status() == ChatStatus::Ready {
                    empty(ui);
                }
                ui.add_space(MARGIN);
                items::show(ui, &mut chat.items, (&mut chat.cache, colors));
                if chat.status() == ChatStatus::Working && chat.permission().is_none() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Working…");
                    });
                }
            });
        });
    act
}

/// A centered column of at most [`COLUMN`] points.
fn column(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let room = ui.available_width();
    let width = (room - MARGIN * 2.0).clamp(1.0, COLUMN);
    let left = ((room - width) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(left);
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui);
        });
    });
}

fn empty(ui: &mut egui::Ui) {
    ui.add_space(ui.available_height() * 0.3);
    ui.vertical_centered(|ui| {
        ui.heading("What can I do for you?");
        ui.weak("The agent works in this project's folder.");
    });
}

/// The agent and model list. A pick keeps the conversation.
fn models(ui: &mut egui::Ui, chat: &Chat, act: &mut Act) {
    let Some(state) = &chat.state else {
        return;
    };
    ui.horizontal(|ui| {
        ui.add_space(MARGIN / 2.0);
        if state.models.is_empty() {
            if state.status == ChatStatus::Ready {
                ui.weak("Update Connor to choose the agent here.");
            }
            return;
        }
        let name = state
            .models
            .iter()
            .find(|m| m.value == state.model)
            .map_or(state.model.as_str(), |m| m.name.as_str());
        let idle = state.status == ChatStatus::Ready && !state.switching && !chat.sending;
        ui.add_enabled_ui(idle, |ui| {
            appearance::menu_button(ui, name, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(DETAIL_HEIGHT * 2.0)
                    .show(ui, |ui| {
                        for model in &state.models {
                            let present = model.value == state.model;
                            if ui.selectable_label(present, &model.name).clicked() {
                                if !present {
                                    *act = Act::Model(model.value.clone());
                                }
                                ui.close();
                            }
                        }
                    });
            });
        });
        if state.switching {
            ui.spinner();
            ui.weak("Moving the conversation…");
        }
    });
}

fn error_line(ui: &mut egui::Ui, text: &str, colors: Colors) {
    let text = egui::RichText::new(text).color(colors.failed);
    ui.add(egui::Label::new(text).selectable(true).wrap());
}

fn framed(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, appearance::control_line()))
        .corner_radius(RADIUS_LARGE)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(8.0);
}

/// What needs the user before the chat goes on.
fn card(ui: &mut egui::Ui, (chat, colors): (&Chat, Colors), act: &mut Act) {
    if chat.permission().is_some() {
        framed(ui, |ui| permission(ui, (chat, colors), act));
    }
    let detail = chat.state.as_ref().and_then(|s| s.error.as_deref());
    match chat.status() {
        ChatStatus::NeedsTrust => framed(ui, |ui| {
            ui.strong("Do you trust this folder?");
            ui.label(
                "Connor can run code from it: hooks, checks, MCP servers and scripts. \
                 The answer is for this start. To save it, run `connor check` here in a terminal.",
            );
            if appearance::primary_button(ui, "Trust and start").clicked() {
                *act = Act::Start { trust: true };
            }
        }),
        ChatStatus::Failed => framed(ui, |ui| {
            let text = chat
                .error
                .as_deref()
                .or(detail)
                .unwrap_or("The chat stopped");
            error_line(ui, text, colors);
            if appearance::secondary_button(ui, "Try again").clicked() {
                *act = Act::Start { trust: false };
            }
        }),
        _ => {
            if let Some(error) = &chat.error {
                error_line(ui, error, colors);
            }
        }
    }
}

fn permission(ui: &mut egui::Ui, (chat, colors): (&Chat, Colors), act: &mut Act) {
    let Some(permission) = chat.permission() else {
        return;
    };
    ui.strong(if permission.title.is_empty() {
        "The agent asks for permission"
    } else {
        &permission.title
    });
    if !permission.detail.is_empty() || !chat.asked.is_empty() {
        egui::ScrollArea::vertical()
            .id_salt("permission")
            .max_height(DETAIL_HEIGHT)
            .show(ui, |ui| {
                let detail = egui::RichText::new(&permission.detail).monospace();
                ui.add(egui::Label::new(detail).selectable(true).wrap());
                items::show_patches(ui, &chat.asked, colors);
            });
    }
    ui.horizontal_wrapped(|ui| {
        for option in &permission.options {
            let clicked = if option.allow {
                appearance::primary_button(ui, &option.name).clicked()
            } else {
                appearance::secondary_button(ui, &option.name).clicked()
            };
            if clicked {
                *act = Act::Answer(permission.id, option.id.clone());
            }
        }
    });
}

#[test]
fn focus_leaves_saved_sidebars_unchanged() {
    let (mut app, _ctx, _dir) = crate::app::tests::support::fixture();
    app.shown_chat("c", ("a", None));
    app.preferences.left_visible = true;
    app.preferences.visible = false;
    app.apply_chat_act("c", Act::Focus);
    assert_eq!(app.chat.focus_tab.as_deref(), Some("c"));
    assert!(app.preferences.left_visible);
    assert!(!app.preferences.visible);
    app.apply_chat_act("c", Act::Focus);
    assert!(app.chat.focus_tab.is_none());
}

/// The message field. Enter sends; Shift+Enter starts a new line.
fn composer(ui: &mut egui::Ui, (id, chat): (&str, &mut Chat), act: &mut Act) {
    let working = chat.status() == ChatStatus::Working;
    let switching = chat.state.as_ref().is_some_and(|s| s.switching);
    let can_send = chat.status() == ChatStatus::Ready
        && !switching
        && !chat.sending
        && !chat.draft.trim().is_empty();
    let field = text_id(id);
    let enter = ui.memory(|m| m.has_focus(field))
        && ui.input_mut(|i| {
            let bare = i.modifiers.is_none();
            bare && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
        });
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(egui::Stroke::new(1.0, appearance::control_line()))
        .corner_radius(RADIUS_LARGE)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("message")
                .max_height(FIELD_HEIGHT)
                .show(ui, |ui| {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut chat.draft)
                            .id(field)
                            .frame(egui::Frame::NONE)
                            .hint_text("Message Connor…")
                            .desired_rows(ROWS)
                            .desired_width(f32::INFINITY)
                            .interactive(!chat.sending),
                    );
                    if std::mem::take(&mut chat.focus) {
                        response.request_focus();
                    }
                });
            ui.add_space(8.0);
            let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(row, layout, |ui| {
                if working {
                    if appearance::secondary_button(ui, "Stop").clicked() {
                        *act = Act::Stop;
                    }
                } else {
                    ui.add_enabled_ui(can_send, |ui| {
                        if appearance::primary_button(ui, "Send").clicked() || (enter && can_send) {
                            *act = Act::Send;
                        }
                    });
                    if chat.status() == ChatStatus::Starting {
                        ui.weak("Starting…");
                        ui.spinner();
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    models(ui, chat, act)
                });
            });
        });
}
