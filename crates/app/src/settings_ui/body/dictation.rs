//! Settings → Dictation: the model file, the language and the status.
//! These are GUI preferences (`ui-preferences.json`), saved at once.
use super::super::state::BrowseTarget;
use crate::composer::dictation::{ENGINE, ModelState, model::MODEL_FILE};
use crate::*;

impl App {
    pub(super) fn dictation_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Dictation");
        let chosen = self.preferences.dictation.model.clone();
        self.composer.dictation.probe(ui.ctx(), chosen.clone());
        if self.field_visible("Model file", "whisper model file choose bundled") {
            self.dictation_model_row(ui, chosen.as_deref());
        }
        if self.field_visible("Language", "dictation language spoken en") {
            let language = &mut self.preferences.dictation.language;
            settings_controls::settings_row(settings_controls::SettingsRowInput {
                ui,
                label: "Language",
                description: "Spoken language code. The bundled model knows English (en) only.",
                add_control: |ui| {
                    ui.add(egui::TextEdit::singleline(language).desired_width(80.0));
                },
            });
        }
        if self.field_visible("Status", "dictation status engine microphone") {
            let status = self.dictation_status();
            settings_controls::settings_row(settings_controls::SettingsRowInput {
                ui,
                label: "Status",
                description: "Audio stays in memory and is never saved or sent.",
                add_control: |ui| {
                    ui.label(status);
                },
            });
        }
        settings_controls::description_line(
            ui,
            "The mic button in the prompt composer records until you click it again. Bind \
             push-to-talk in Keymap. Text goes into the draft only; nothing is sent.",
        );
    }

    fn dictation_model_row(&mut self, ui: &mut egui::Ui, chosen: Option<&std::path::Path>) {
        let shown = chosen.map_or_else(
            || format!("Bundled ({MODEL_FILE})"),
            |path| path.display().to_string(),
        );
        let mut pick = false;
        let mut reset = false;
        settings_controls::settings_row(settings_controls::SettingsRowInput {
            ui,
            label: "Model file",
            description: "A whisper.cpp ggml model. Terminator never downloads one.",
            add_control: |ui| {
                ui.add(egui::Label::new(shown).truncate());
                pick = ui.button("Choose model file…").clicked();
                reset = chosen.is_some() && ui.button("Use bundled").clicked();
            },
        });
        if pick {
            self.request_pick(PickKind::Browse(BrowseTarget::DictationModel));
        }
        if reset {
            self.preferences.dictation.model = None;
        }
    }

    fn dictation_status(&self) -> String {
        if !ENGINE {
            return "This build has no dictation engine.".into();
        }
        match &self.composer.dictation.model {
            ModelState::Unknown => "Looking for the model…".into(),
            ModelState::Missing => "Model not found. Choose a model file.".into(),
            ModelState::Found(path) => format!("Ready: {}", path.display()),
        }
    }
}
