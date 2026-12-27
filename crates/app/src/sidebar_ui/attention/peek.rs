//! Session peek: a read-only live view of one session's screen in a popup.
//! It reads with `Request::Screen` (`screen-v1`) or, on older daemons, the
//! saved scrollback. Nothing is sent to the PTY: while the popup shows,
//! every terminal input gate is closed, and Esc closes it.
use crate::{After, App, Job, appearance};
use eframe::egui;
use std::time::{Duration, Instant};
use terminator_core::{Request, SCREEN_CAPABILITY};

const REFRESH_EVERY: Duration = Duration::from_secs(1);

fn peek_key(session: &str) -> String {
    format!("peek:{session}")
}

impl App {
    /// Opens (or refreshes) the peek of `session`. The last screen stays
    /// visible while a new read is in flight.
    pub(crate) fn open_session_peek(&mut self, session: &str) {
        let key = peek_key(session);
        if self.loading.contains(&key) {
            self.triage.peek = Some(session.to_owned());
            return;
        }
        self.loading.insert(key.clone());
        let live = self
            .state
            .sessions
            .iter()
            .find(|s| s.id == session)
            .is_some_and(|s| s.lifecycle.live());
        let screen = live
            && self
                .state
                .capabilities
                .iter()
                .any(|c| c == SCREEN_CAPABILITY);
        let request = if screen {
            Request::Screen {
                session: session.to_owned(),
            }
        } else {
            Request::History {
                session: session.to_owned(),
            }
        };
        let _ = self.jobs.send(Job::rpc(request, After::Text(key)));
        self.triage.peek = Some(session.to_owned());
        self.triage.peek_poll = Some(Instant::now());
    }

    pub(crate) fn close_session_peek(&mut self) {
        self.triage.peek_poll = None;
        if let Some(session) = self.triage.peek.take() {
            let key = peek_key(&session);
            self.texts.remove(&key);
            self.loading.remove(&key);
        }
    }

    /// The peek popup. Esc and Close end it; it refreshes while open.
    pub(crate) fn session_peek_modal(&mut self, ctx: &egui::Context) {
        let Some(session) = self.triage.peek.clone() else {
            return;
        };
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_session_peek();
            return;
        }
        let key = peek_key(&session);
        let loading = self.loading.contains(&key);
        let record = self.state.sessions.iter().find(|s| s.id == session);
        let label = record.map_or_else(|| "Session".to_owned(), |s| s.label.clone());
        let live = record.is_some_and(|s| s.lifecycle.live());
        let due = live
            && !loading
            && self
                .triage
                .peek_poll
                .is_none_or(|last| last.elapsed() >= REFRESH_EVERY);
        let presented = self.present_session(&session);
        let agent = presented.brand_label.clone();
        let status = presented.status_label.clone();
        let mut open = true;
        let mut refresh = false;
        let mut close = false;
        let mut open_terminal = false;
        let text = self.texts.get(&key).cloned();
        self.popups
            .centered(ctx, "Peek")
            .id(egui::Id::unique("session-peek"))
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size(egui::vec2(760.0, 480.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(&label);
                    if let Some(agent) = &agent {
                        ui.weak(format!("· {agent}"));
                    }
                    ui.weak(if live {
                        format!("· {status} · read only")
                    } else {
                        "· ended · read only".to_owned()
                    });
                    if loading && text.is_some() {
                        ui.add(egui::Spinner::new().size(appearance::FONT_SMALL));
                    }
                    appearance::footer_row(ui, |ui| {
                        close = appearance::sidebar_action(ui, "X", "Close (Esc)").clicked();
                        refresh =
                            appearance::sidebar_action(ui, "RefreshCw", "Read the screen again")
                                .clicked();
                        open_terminal = ui
                            .add_enabled_ui(live, |ui| {
                                appearance::secondary_button(ui, "Open terminal")
                            })
                            .inner
                            .on_hover_text("Show this agent's terminal in its project")
                            .on_disabled_hover_text("This session has ended.")
                            .clicked();
                    });
                });
                ui.separator();
                peek_body(ui, (&session, text.as_deref(), loading));
            });
        if live {
            ctx.request_repaint_after(REFRESH_EVERY);
        }
        if open_terminal {
            self.close_session_peek();
            self.go_session(&session);
        } else if close || !open {
            self.close_session_peek();
        } else if (refresh && !loading) || due {
            self.open_session_peek(&session);
        }
    }
}

fn peek_body(ui: &mut egui::Ui, (session, text, loading): (&str, Option<&str>, bool)) {
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(10)
        .show(ui, |ui| {
            let height = ui.available_height().max(240.0);
            ui.set_min_height(height);
            match text {
                None => {
                    ui.horizontal(|ui| {
                        if loading {
                            ui.add(egui::Spinner::new().size(appearance::FONT_SMALL));
                        }
                        ui.weak("Reading the screen…");
                    });
                }
                Some(text) => {
                    let scroll_id = egui::Id::unique(("session-peek-bottom", session));
                    let stick = ui
                        .data(|data| data.get_temp::<bool>(scroll_id))
                        .unwrap_or(true);
                    let output = egui::ScrollArea::both()
                        .id_salt(("session-peek-text", session))
                        .stick_to_bottom(stick)
                        .auto_shrink(false)
                        .max_height(height)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(text).monospace())
                                    .selectable(true)
                                    .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                    let at_bottom = output.state.clamped_offset().y + output.inner_rect.height()
                        >= output.content_size.y - 4.0;
                    ui.data_mut(|data| data.insert_temp(scroll_id, at_bottom));
                }
            }
        });
}
