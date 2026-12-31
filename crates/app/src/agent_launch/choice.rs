//! The Agent and Model lists of a flow step and of a swarm role. Both edit
//! one command text; a command that is not a plain agent command shows as
//! "Custom command" and only its text field changes it.
use crate::appearance;
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};
use terminator_core::{
    State,
    agents::{
        self,
        command::{AgentCommand, check_agent_model, model_aliases, takes_model},
    },
};

const CUSTOM: &str = "Custom command";
const DEFAULT_MODEL: &str = "Default — from the agent's settings";
const LIST_HEIGHT: f32 = 320.0;

/// Models that live agents reported in their hooks, by agent kind.
pub(crate) type ReportedModels = BTreeMap<String, BTreeSet<String>>;

/// The models in `state`. A display name with spaces is not a CLI value.
pub(crate) fn reported_models(state: &State) -> ReportedModels {
    let mut models = ReportedModels::new();
    for agent in &state.agents {
        let usage = state.agent_usage.get(&agent.invocation_id);
        if let Some(model) = usage.and_then(|usage| usage.model.as_deref())
            && takes_model(&agent.kind)
            && !model.contains(char::is_whitespace)
            && check_agent_model(&agent.kind, model).is_ok()
        {
            let known = models.entry(agent.kind.clone()).or_default();
            known.insert(model.to_owned());
        }
    }
    models
}

/// One Agent list and one Model list over the same command text.
pub(crate) struct AgentChoice<'a> {
    pub(crate) id: egui::Id,
    /// What an empty command means, when it is allowed.
    pub(crate) blank: Option<&'a str>,
    pub(crate) width: f32,
    pub(crate) reported: &'a ReportedModels,
}

impl AgentChoice<'_> {
    /// Whether the command text field shows: the command is not a plain
    /// agent command, or the user picked "Custom command".
    pub(crate) fn is_custom(&self, ui: &egui::Ui, command: &str) -> bool {
        ui.data(|data| data.get_temp::<bool>(self.id))
            .unwrap_or(false)
            || (AgentCommand::parse(command).is_none()
                && !(self.blank.is_some() && command.trim().is_empty()))
    }

    pub(crate) fn agent_list(&self, ui: &mut egui::Ui, command: &mut String) {
        let custom = self.is_custom(ui, command);
        let kind = AgentCommand::parse(command)
            .filter(|_| !custom)
            .map(|agent| agent.kind);
        let shown = match kind {
            _ if custom => CUSTOM,
            Some(kind) => agents::display_name(kind),
            None => self.blank.unwrap_or(CUSTOM),
        };
        let mut pick = None;
        let list = self.list("agent", shown, agent_list_height());
        list.show_ui(ui, |ui| {
            if let Some(blank) = self.blank
                && ui
                    .selectable_label(!custom && kind.is_none(), blank)
                    .clicked()
            {
                pick = Some((false, Some("")));
            }
            for info in agents::CATALOG {
                if ui
                    .selectable_label(kind == Some(info.kind), info.name)
                    .clicked()
                {
                    // The same agent keeps its path and its other flags.
                    let program = info.exes.first().copied();
                    let same = AgentCommand::parse(command).is_some_and(|a| a.kind == info.kind);
                    pick = Some((false, program.filter(|_| !same)));
                }
            }
            ui.separator();
            if ui.selectable_label(custom, CUSTOM).clicked() {
                pick = Some((true, None));
            }
        });
        if let Some((custom, text)) = pick {
            ui.data_mut(|data| data.insert_temp(self.id, custom));
            if let Some(text) = text {
                text.clone_into(command);
            }
        }
    }

    /// Paints nothing for a custom command or an agent with no known flag.
    pub(crate) fn model_list(&self, ui: &mut egui::Ui, command: &mut String) {
        let Some(agent) = self.model_agent(ui, command) else {
            return;
        };
        let shown = agent.model.as_deref().unwrap_or("Default");
        let mut names: Vec<&str> = model_aliases(agent.kind).to_vec();
        let reported = self.reported.get(agent.kind).into_iter().flatten();
        for name in reported.map(String::as_str).chain(agent.model.as_deref()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let mut pick = None;
        self.list("model", shown, LIST_HEIGHT)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(agent.model.is_none(), DEFAULT_MODEL)
                    .clicked()
                {
                    pick = agent.with_model(None).ok();
                }
                for name in names {
                    let chosen = agent.model.as_deref() == Some(name);
                    if ui.selectable_label(chosen, name).clicked() {
                        pick = agent.with_model(Some(name)).ok();
                    }
                }
                ui.separator();
                if let Some(text) = self.other_model(ui, &agent) {
                    pick = Some(text);
                }
                if pick.is_some() {
                    ui.close();
                }
            });
        if let Some(text) = pick {
            *command = text;
        }
    }

    /// Whether [`Self::model_list`] paints a list for `command`.
    pub(crate) fn has_models(&self, ui: &egui::Ui, command: &str) -> bool {
        self.model_agent(ui, command).is_some()
    }

    fn model_agent(&self, ui: &egui::Ui, command: &str) -> Option<AgentCommand> {
        AgentCommand::parse(command)
            .filter(|agent| takes_model(agent.kind) && !self.is_custom(ui, command))
    }

    /// The free model name. Enter or Use takes it; a refused name says why.
    fn other_model(&self, ui: &mut egui::Ui, agent: &AgentCommand) -> Option<String> {
        let id = self.id.with("other-model");
        let mut name: String = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let mut used = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                appearance::singleline(&mut name)
                    .hint_text(if agent.kind == "opencode" {
                        "provider/model"
                    } else {
                        "Type another model name…"
                    })
                    .desired_width(190.0),
            );
            used = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let ready = !name.trim().is_empty();
            used |= ui.add_enabled(ready, egui::Button::new("Use")).clicked();
        });
        let result = (!name.trim().is_empty()).then(|| agent.with_model(Some(&name)));
        if let Some(Err(error)) = &result {
            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
        }
        let taken = result.and_then(Result::ok).filter(|_| used);
        if taken.is_some() {
            name.clear();
        }
        ui.data_mut(|data| data.insert_temp(id, name));
        taken
    }

    fn list(&self, part: &str, shown: &str, height: f32) -> egui::ComboBox<'static> {
        egui::ComboBox::from_id_salt(self.id.with(part))
            .width(self.width)
            .height(height)
            .truncate()
            .selected_text(shown)
    }
}

/// Tall enough for the blank row, every catalog agent, the separator and
/// "Custom command"; the catalog grows, so the height does too.
fn agent_list_height() -> f32 {
    let rows =
        f32::from(u16::try_from(agents::CATALOG.len().saturating_add(3)).unwrap_or(u16::MAX));
    LIST_HEIGHT.max(rows * 24.0)
}
