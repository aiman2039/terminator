//! Settings → Plugins: install a local folder or `.zip`, enable after
//! reading every command, disable and remove. Settings → Appearance also
//! lists the enabled plugins' themes; a pick only fills the draft.
use super::super::state::BrowseTarget;
use crate::*;
use terminator_plugins::{Loaded, Plugin};

/// One click in the plugin list.
enum PluginAct {
    AskEnable(String),
    Enable(String),
    Disable(String),
    AskRemove(String),
    Remove(String),
    Cancel,
}

impl App {
    pub(super) fn plugin_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Plugins");
        if !self.field_visible(
            "Plugins",
            "plugins plugin install zip folder enable disable remove themes tasks flows launch \
             layouts commands extension",
        ) {
            return;
        }
        settings_controls::description_line(
            ui,
            "Data-only plugins add themes, tasks, flows and launch layouts. They run no code of \
             their own and download nothing. A new plugin stays off until you enable it.",
        );
        self.plugin_install_row(ui);
        ui.add_space(8.0);
        if self.plugins.list.is_empty() {
            ui.weak("No plugins installed.");
        }
        let mut act = None;
        let list = self.plugins.list.clone();
        for plugin in &list {
            ui.separator();
            if let Some(clicked) = self.plugin_row(ui, plugin) {
                act = Some(clicked);
            }
        }
        match act {
            Some(PluginAct::AskEnable(id)) => self.plugins.confirm_enable = Some(id),
            Some(PluginAct::Enable(id)) => self.enable_plugin(&id),
            Some(PluginAct::Disable(id)) => self.disable_plugin(&id),
            Some(PluginAct::AskRemove(id)) => self.plugins.confirm_remove = Some(id),
            Some(PluginAct::Remove(id)) => self.remove_plugin(&id),
            Some(PluginAct::Cancel) => {
                self.plugins.confirm_enable = None;
                self.plugins.confirm_remove = None;
            }
            None => {}
        }
    }

    fn plugin_install_row(&mut self, ui: &mut egui::Ui) {
        let busy = self.plugins.busy();
        let failed = appearance::color(&self.theme.status_failed);
        let mut pick = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Install folder…"))
                .clicked()
            {
                pick = Some(BrowseTarget::PluginFolder);
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Install .zip…"))
                .clicked()
            {
                pick = Some(BrowseTarget::PluginZip);
            }
            if ui.button("Reload").clicked() {
                self.reload_plugins();
            }
        });
        match &self.plugins.note {
            Some((true, text)) => {
                ui.weak(text);
            }
            Some((false, text)) => {
                ui.colored_label(failed, text);
            }
            None => {}
        }
        if let Some(target) = pick {
            self.request_pick(PickKind::Browse(target));
        }
    }

    /// One plugin: name, version, state, error or contributions, buttons,
    /// and the Enable or Remove confirmation when it is asked.
    fn plugin_row(&self, ui: &mut egui::Ui, plugin: &Plugin) -> Option<PluginAct> {
        let id = plugin.folder.clone();
        let failed = appearance::color(&self.theme.status_failed);
        let on = plugin.enabled(&self.preferences.enabled_plugins);
        let loaded = match &plugin.loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                ui.strong(format!("{id} (disabled)"));
                ui.colored_label(failed, error);
                return remove_button(ui, &id, self.plugins.confirm_remove.as_deref());
            }
        };
        let manifest = &loaded.manifest;
        ui.horizontal(|ui| {
            ui.strong(&manifest.name);
            ui.weak(format!("{id} {}", manifest.version));
            ui.weak(if on { "On" } else { "Off" });
        });
        if let Some(text) = &manifest.description {
            ui.weak(text);
        }
        ui.weak(summary(loaded));
        if self.plugins.confirm_enable.as_deref() == Some(id.as_str()) {
            return enable_confirmation(ui, &id, loaded);
        }
        let mut act = None;
        ui.horizontal(|ui| {
            if on && ui.button("Disable").clicked() {
                act = Some(PluginAct::Disable(id.clone()));
            }
            if !on && ui.button("Enable…").clicked() {
                act = Some(PluginAct::AskEnable(id.clone()));
            }
        });
        act.or_else(|| remove_button(ui, &id, self.plugins.confirm_remove.as_deref()))
    }

    /// Settings → Appearance: the enabled plugins' themes. A pick fills
    /// the draft like a preset; Apply saves it.
    pub(super) fn plugin_theme_row(&mut self, ui: &mut egui::Ui) {
        let themes = self.plugin_themes();
        if themes.is_empty() || !self.field_visible("Plugin theme", "plugin theme preset") {
            return;
        }
        let mut picked = None;
        settings_controls::settings_row(settings_controls::SettingsRowInput {
            ui,
            label: "Plugin theme",
            description: "Themes of enabled plugins. A pick fills the colors; Apply saves them.",
            add_control: |ui| {
                egui::ComboBox::from_id_salt("plugin-theme")
                    .selected_text("Choose…")
                    .show_ui(ui, |ui| {
                        for (index, (label, _)) in themes.iter().enumerate() {
                            if ui.selectable_label(false, label).clicked() {
                                picked = Some(index);
                            }
                        }
                    });
            },
        });
        if let Some((_, config)) = picked.and_then(|index| themes.get(index)) {
            self.preview_plugin_theme(config);
        }
    }
}

fn summary(loaded: &Loaded) -> String {
    let contents = &loaded.contents;
    format!(
        "{}, {}, {}, {}",
        appearance::count_noun(contents.themes.len(), "theme"),
        appearance::count_noun(contents.tasks.len(), "task"),
        appearance::count_noun(contents.flows.len(), "flow"),
        appearance::count_noun(contents.layouts.len(), "launch layout"),
    )
}

/// Every command the plugin holds, then Enable or Cancel.
fn enable_confirmation(ui: &mut egui::Ui, id: &str, loaded: &Loaded) -> Option<PluginAct> {
    let commands = &loaded.contents.commands;
    if commands.is_empty() {
        settings_controls::description_line(ui, "This plugin has no commands.");
    } else {
        settings_controls::description_line(
            ui,
            "These commands can run in your shell or go to an agent, only when you click Run \
             or Open. A project you marked not trusted refuses them.",
        );
        for line in commands {
            ui.label(egui::RichText::new(&line.source).small().weak());
            ui.monospace(&line.text);
        }
    }
    let mut act = None;
    ui.horizontal(|ui| {
        if appearance::primary_button(ui, "Enable").clicked() {
            act = Some(PluginAct::Enable(id.to_owned()));
        }
        if ui.button("Cancel").clicked() {
            act = Some(PluginAct::Cancel);
        }
    });
    act
}

/// Remove, then Remove plugin folder or Cancel.
fn remove_button(ui: &mut egui::Ui, id: &str, asked: Option<&str>) -> Option<PluginAct> {
    let mut act = None;
    ui.horizontal(|ui| {
        if asked == Some(id) {
            ui.weak("Delete the plugin folder?");
            if ui.button("Remove plugin").clicked() {
                act = Some(PluginAct::Remove(id.to_owned()));
            }
            if ui.button("Cancel").clicked() {
                act = Some(PluginAct::Cancel);
            }
        } else if ui.button("Remove…").clicked() {
            act = Some(PluginAct::AskRemove(id.to_owned()));
        }
    });
    act
}
