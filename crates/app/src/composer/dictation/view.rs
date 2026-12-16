//! Dictation in the composer window: the mic button, the red recording
//! chip, the push-to-talk key and the insert at the caret.
use super::signal::insert_at;
use super::{ENGINE, MAX_RECORDING, Phase};
use crate::composer::Composer;
use crate::composer::view::text_id;
use crate::{Action, App, BrowseTarget, PickKind, appearance, shortcuts};
use eframe::egui;
use std::time::Duration;

impl App {
    /// Each frame, before the composer paints: closes the microphone when
    /// the composer closed or moved to another agent, stops at the time
    /// cap or on push-to-talk release, and inserts a finished result.
    pub(crate) fn poll_dictation(&mut self, ctx: &egui::Context) {
        let target = self.composer.open.as_ref().map(|open| open.target.clone());
        let dictation = &mut self.composer.dictation;
        if dictation.busy() && target.as_deref() != Some(dictation.target.as_str()) {
            dictation.cancel();
        }
        if let Phase::Recording { by_key, .. } = dictation.phase {
            let released = by_key && !self.dictation_key_down(ctx);
            if released || self.composer.dictation.elapsed() >= MAX_RECORDING {
                self.stop_dictation(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        let Some(words) = self.composer.dictation.poll() else {
            return;
        };
        if let Some(open) = self.composer.open.as_mut() {
            insert_dictation(ctx, open, &words);
        }
    }

    /// The bound push-to-talk key is still held.
    fn dictation_key_down(&self, ctx: &egui::Context) -> bool {
        let key = shortcuts::binding(&self.state.settings.keybindings, Action::Dictate.id());
        shortcuts::parse(&key).is_some_and(|chord| ctx.input(|i| i.key_down(chord.key)))
    }

    fn stop_dictation(&mut self, ctx: &egui::Context) {
        let prefs = &self.preferences.dictation;
        let (chosen, language) = (prefs.model.clone(), prefs.language.clone());
        self.composer.dictation.stop(ctx, chosen, &language);
    }

    /// The mic button click (or the key) for the composer of `target`:
    /// starts or stops recording.
    pub(crate) fn toggle_dictation(&mut self, ctx: &egui::Context, target: &str, by_key: bool) {
        if self.composer.dictation.recording() {
            self.stop_dictation(ctx);
        } else if !self.composer.dictation.busy() {
            self.composer.dictation.start(target, by_key);
            ctx.request_repaint();
        }
    }

    /// Find Action's "Dictate": a toggle for the open composer.
    pub(crate) fn dictation_action(&mut self, ctx: &egui::Context) {
        match self.composer.open.as_ref().map(|open| open.target.clone()) {
            Some(target) => self.toggle_dictation(ctx, &target, false),
            None => self.info = Some("Open the prompt composer to dictate.".into()),
        }
    }

    /// The push-to-talk key. Its chord is always consumed, so it never
    /// reaches a terminal; it records only while the composer is open.
    pub(crate) fn dictation_shortcut(&mut self, ctx: &egui::Context) {
        let key = shortcuts::binding(&self.state.settings.keybindings, Action::Dictate.id());
        if key.is_empty() || !shortcuts::consume(ctx, &key) {
            return;
        }
        let target = self.composer.open.as_ref().map(|open| open.target.clone());
        // Key repeat while held: already recording.
        if let Some(target) = target
            && !self.composer.dictation.busy()
        {
            self.toggle_dictation(ctx, &target, true);
        }
    }

    /// Esc while dictating cancels it (and does not close the composer).
    pub(crate) fn dictation_escape(&mut self, ctx: &egui::Context) {
        if self.composer.dictation.busy()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.composer.dictation.cancel();
            self.composer.dictation.note = Some("Dictation cancelled.".into());
        }
    }

    /// The mic button, the recording chip and the last note. True when
    /// the mic button was clicked.
    pub(crate) fn dictation_row(&mut self, ui: &mut egui::Ui) -> bool {
        let dictation = &self.composer.dictation;
        let mut clicked = false;
        ui.horizontal(|ui| {
            let why = (!ENGINE).then_some("This build has no dictation engine");
            let tip = if dictation.recording() {
                "Stop and insert the text"
            } else {
                "Dictate into the draft"
            };
            let button = appearance::enabled_unless(ui, why, |ui| {
                appearance::selectable_icon(appearance::SelectableIconInput {
                    ui,
                    icon: "Mic",
                    tip,
                    selected: dictation.recording(),
                })
            });
            clicked = button.clicked() && ENGINE;
            match dictation.phase {
                Phase::Recording { .. } => recording_chip(ui, dictation.elapsed()),
                Phase::Transcribing { .. } => {
                    ui.spinner();
                    ui.weak("Transcribing… Esc cancels.");
                }
                Phase::Idle => {}
            }
        });
        clicked
    }

    /// The last dictation hint, with the model picker when it is missing.
    pub(crate) fn dictation_note(&mut self, ui: &mut egui::Ui) {
        let Some(note) = self.composer.dictation.note.clone() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.weak(&note);
            if note.starts_with("Model not found") && ui.button("Choose model file…").clicked() {
                self.request_pick(PickKind::Browse(BrowseTarget::DictationModel));
            }
        });
    }
}

/// The red chip: recording time and the Esc hint.
fn recording_chip(ui: &mut egui::Ui, elapsed: Duration) {
    let secs = elapsed.as_secs();
    let text = format!("● REC {}:{:02}", secs / 60, secs % 60);
    egui::Frame::new()
        .fill(ui.visuals().error_fg_color)
        .corner_radius(appearance::RADIUS_SMALL)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(appearance::FONT_CAPTION)
                    .color(egui::Color32::WHITE),
            );
        });
    ui.weak("Esc cancels.");
}

/// Puts `words` at the caret as one undo step and moves the caret after
/// them. Only the draft changes: nothing is pasted or sent.
pub(crate) fn insert_dictation(ctx: &egui::Context, open: &mut Composer, words: &str) {
    let before = open.text.clone();
    let (text, caret) = insert_at(&open.text, open.caret, words);
    open.text = text;
    open.caret = caret;
    open.focus = true;
    let chars = open
        .text
        .get(..caret)
        .map_or(0, |head| head.chars().count());
    let Some(mut state) = egui::TextEdit::load_state(ctx, text_id()) else {
        return;
    };
    let old = state.cursor.char_range().unwrap_or_default();
    let mut undoer = state.undoer();
    undoer.add_undo(&(old, before));
    state.set_undoer(undoer);
    let at = egui::text::CCursor::new(chars);
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(at)));
    state.store(ctx, text_id());
}
