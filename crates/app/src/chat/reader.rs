//! Local snapshots of assistant messages. Playback never sends input.
use super::*;
use crate::appearance;
use terminator_core::agents::transcript::Turn;

#[derive(Default)]
pub(crate) struct Reader {
    target: Option<(String, bool)>,
    replies: Vec<String>,
    index: usize,
    words: Vec<String>,
    cursor: usize,
    due: Option<Instant>,
    speed: bool,
    wpm: Option<u32>,
}

impl Reader {
    fn select(&mut self, index: usize) {
        self.index = index;
        self.words = self
            .replies
            .get(index)
            .map_or("", String::as_str)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        self.cursor = 0;
        self.due = None;
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .selectable_value(&mut self.speed, false, "Full text")
                .clicked()
            {
                self.due = None;
            }
            ui.selectable_value(&mut self.speed, true, "Speed");
        });
        appearance::slider(
            ui,
            egui::Slider::new(self.wpm.get_or_insert(300), 100..=900)
                .step_by(25.0)
                .text("WPM"),
        );
    }

    fn advance(&mut self, now: Instant) {
        if self.due.is_some_and(|d| now >= d) {
            if self.cursor.saturating_add(1) >= self.words.len() {
                self.due = None;
            } else {
                self.cursor = self.cursor.saturating_add(1);
                self.schedule(now);
            }
        }
    }

    fn schedule(&mut self, now: Instant) {
        self.due = now.checked_add(Duration::from_millis(
            60000_u64
                .checked_div(u64::from(self.wpm.unwrap_or(300)))
                .unwrap_or(200),
        ));
    }

    /// Close and reply navigation. Returns whether to close the reader.
    fn header(&mut self, ui: &mut egui::Ui) -> bool {
        let mut close = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        ui.horizontal_wrapped(|ui| {
            close |= appearance::sidebar_action(ui, "X", "Close reader (Esc)").clicked();
            ui.strong("Reader");
            if self.replies.is_empty() {
                return;
            }
            if ui
                .add_enabled(self.index > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.select(self.index.saturating_sub(1));
            }
            ui.label(format!(
                "{} / {}",
                self.index.saturating_add(1),
                self.replies.len()
            ));
            if ui
                .add_enabled(
                    self.index.saturating_add(1) < self.replies.len(),
                    egui::Button::new("Next"),
                )
                .clicked()
            {
                self.select(self.index.saturating_add(1));
            }
        });
        close
    }

    fn show(&mut self, ui: &mut egui::Ui, note: Option<String>) -> bool {
        let close = self.header(ui);
        if self.words.is_empty() {
            ui.weak(note.as_deref().unwrap_or("No completed replies yet."));
            return close;
        }
        self.settings(ui);
        ui.separator();
        if self.speed {
            let now = Instant::now();
            self.advance(now);
            ui.add_space(ui.available_height() * 0.23);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(self.words.get(self.cursor).map_or("", String::as_str))
                        .size(appearance::FONT_TITLE)
                        .strong(),
                );
                ui.add_space(18.0);
                if ui
                    .button(if self.due.is_some() { "Pause" } else { "Play" })
                    .clicked()
                {
                    if self.due.is_some() {
                        self.due = None;
                    } else {
                        if self.cursor.saturating_add(1) == self.words.len() {
                            self.cursor = 0;
                        }
                        self.schedule(now);
                    }
                }
                if ui.button("Rewind 10 words").clicked() {
                    self.cursor = self.cursor.saturating_sub(10);
                }
                ui.weak(format!(
                    "Word {} of {}",
                    self.cursor.saturating_add(1),
                    self.words.len()
                ));
            });
            if let Some(due) = self.due {
                ui.ctx()
                    .request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("reader", &self.target, self.index))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(self.replies.get(self.index).map_or("", String::as_str))
                            .selectable(true)
                            .wrap(),
                    );
                });
        }
        close
    }
}

impl App {
    pub(super) fn prune_reader(&mut self) {
        if let Some((id, terminal)) = &self.chat.reader.target {
            let open = if *terminal {
                let pane = Tab::Terminal(id.clone());
                self.state
                    .sessions
                    .iter()
                    .find(|s| s.id == *id)
                    .is_some_and(|s| {
                        self.is_strip_session(&s.project_id, id)
                            || self.floating_tabs().any(|(_, t)| t == &pane)
                            || self.layouts.get(&s.project_id).is_some_and(|w| {
                                w.tabs.iter().any(|t| t.layout.find_tab(&pane).is_some())
                            })
                    })
            } else {
                self.chat_tabs().contains(id)
            };
            if !open {
                self.end_reader();
            }
        }
    }
    pub(crate) fn has_reader(&self, sid: &str) -> bool {
        self.state.agents.iter().any(|a| a.session_id == sid)
    }
    pub(crate) fn reading_terminal(&self, sid: &str) -> bool {
        matches!(&self.chat.reader.target,Some((id,true)) if id==sid)
    }
    pub(crate) fn end_reader(&mut self) {
        let r = &mut self.chat.reader;
        if matches!(r.target, Some((_, true))) {
            self.transcript.close();
            let thinking = self.transcript.show_thinking;
            self.transcript = Default::default();
            self.transcript.show_thinking = thinking;
        }
        *r = Reader {
            speed: r.speed,
            wpm: r.wpm,
            ..Reader::default()
        };
    }
    pub(crate) fn start_reader(&mut self, id: &str, terminal: bool) {
        let toggle = self
            .chat
            .reader
            .target
            .as_ref()
            .is_some_and(|(s, t)| s == id && *t == terminal);
        self.end_reader();
        if toggle {
            return;
        }
        if terminal {
            self.open_transcript(id);
        }
        self.chat.reader.target = Some((id.to_owned(), terminal));
    }
    pub(crate) fn toggle_reader(&mut self) {
        let target = if let Some(tab) = &self.float_focus {
            Some(tab.clone())
        } else if let Some(id) = &self.active_session
            && (self.strip_focused()
                || self
                    .floating_tabs()
                    .any(|(_, t)| matches!(t,Tab::Terminal(s) if s==id)))
        {
            Some(Tab::Terminal(id.clone()))
        } else {
            self.selected
                .as_ref()
                .and_then(|p| self.layouts.get(p))
                .and_then(|w| w.active_pane())
                .cloned()
        };
        match target {
            Some(Tab::Chat { id, .. }) => self.start_reader(&id, false),
            Some(Tab::Terminal(id)) if self.has_reader(&id) => self.start_reader(&id, true),
            _ if self.chat.reader.target.is_some() => self.end_reader(),
            _ => self.info = Some("Select an agent terminal or a chat.".into()),
        }
    }
    pub(crate) fn reader_button(&mut self, r: egui::Response, id: &str, terminal: bool) {
        r.context_menu(|ui| self.chat.reader.settings(ui));
        if r.clicked() {
            self.start_reader(id, terminal);
        }
    }
    pub(crate) fn reader_body(&mut self, ui: &mut egui::Ui, id: &str, terminal: bool) -> bool {
        if terminal && self.reading_terminal(id) && self.chat.reader.replies.is_empty() {
            self.transcript_tick();
            ui.ctx()
                .request_repaint_after(terminator_core::agents::transcript::POLL_INTERVAL);
        }
        let r = &mut self.chat.reader;
        if !matches!(&r.target,Some((s,t)) if s==id && *t==terminal) {
            return false;
        }
        if r.replies.is_empty() {
            if terminal {
                let running = self.state.agents.iter().any(|a| {
                    a.session_id == id
                        && matches!(
                            a.state,
                            terminator_core::AgentState::Running
                                | terminator_core::AgentState::WaitingPermission
                        )
                });
                let turns = &self.transcript.turns;
                let end = if running {
                    turns
                        .iter()
                        .rposition(|t| matches!(t, Turn::User(_)))
                        .unwrap_or(0)
                } else {
                    turns.len()
                };
                r.replies = turns
                    .get(..end)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|t| match t {
                        Turn::Assistant(s) if !s.trim().is_empty() => Some(s.clone()),
                        _ => None,
                    })
                    .collect();
            } else if let Some(chat) = self.chat.chats.get(id) {
                if chat.status() == ChatStatus::Starting
                    || chat.state.as_ref().is_some_and(|s| s.more || s.switching)
                {
                    if r.show(ui, Some("Loading conversation…".into())) {
                        self.end_reader();
                    }
                    return true;
                }
                let end = if chat.status() == ChatStatus::Working || chat.permission().is_some() {
                    chat.items
                        .iter()
                        .rposition(items::Shown::is_user)
                        .unwrap_or(0)
                } else {
                    chat.items.len()
                };
                r.replies = chat
                    .items
                    .get(..end)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(items::Shown::reply)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            if !r.replies.is_empty() {
                r.select(r.replies.len().saturating_sub(1));
            }
        }
        let note = terminal.then(|| self.transcript.reader_note()).flatten();
        if r.show(ui, note) {
            self.end_reader();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_stops_at_last_word_and_navigation_resets_it() {
        let mut r = Reader {
            replies: vec!["Earlier".into(), "one two".into()],
            ..Default::default()
        };
        r.select(1);
        let now = Instant::now();
        r.schedule(now);
        r.advance(now + Duration::from_millis(199));
        assert_eq!(r.cursor, 0);
        r.advance(now + Duration::from_millis(200));
        assert_eq!(r.cursor, 1);
        r.advance(now + Duration::from_millis(400));
        assert!(r.due.is_none());
        r.select(0);
        assert_eq!(r.words, ["Earlier"]);
        assert_eq!(r.cursor, 0);
    }
}
