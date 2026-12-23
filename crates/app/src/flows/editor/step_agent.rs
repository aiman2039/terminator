//! The Agent, Model and Machine fields of a step in the inspector.
use super::inspector::{Show, error_line, field};
use super::model::Node;
use crate::agent_launch::AgentChoice;
use crate::appearance;
use terminator_core::flow::machines::Wanted;

/// The Agent and Model lists, or the command text of a custom command.
/// The step's command stays the only text that the flow file keeps.
pub(super) fn command_fields(
    ui: &mut egui::Ui,
    id: egui::Id,
    command: &mut String,
    (show, error): (&Show<'_>, Option<&str>),
) {
    let gap = ui.spacing().item_spacing.x;
    let choice = AgentChoice {
        id,
        blank: None,
        width: (ui.available_width() - gap) / 2.0,
        reported: show.models,
    };
    let caption = |ui: &mut egui::Ui, text: &str| {
        ui.label(
            egui::RichText::new(text)
                .size(appearance::FONT_CAPTION)
                .weak(),
        );
    };
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            caption(ui, "Agent");
            choice.agent_list(ui, command);
        });
        if choice.has_models(ui, command) {
            ui.vertical(|ui| {
                caption(ui, "Model");
                choice.model_list(ui, command);
            });
        }
    });
    ui.add_space(6.0);
    if choice.is_custom(ui, command) {
        field(ui, ("Command", "For example cargo test", 1), command, error);
    } else {
        ui.weak(format!("Runs as: {}", command.trim()));
        error_line(ui, error);
        ui.add_space(6.0);
    }
}

/// The Machine list of a step that can run on a verified remote agent. It
/// offers only agents that started with the step's model.
pub(super) fn machine_field(
    ui: &mut egui::Ui,
    value: &mut Node,
    (show, id, inherits_winner): (&Show<'_>, &str, bool),
) {
    let Node::Step {
        machine,
        command,
        prompt,
        cwd,
        worktree,
        race_agents,
        race_count,
        ..
    } = value
    else {
        return;
    };
    let local = [cwd, worktree, race_agents, race_count]
        .iter()
        .any(|text| !text.trim().is_empty());
    if prompt.trim().is_empty() || local {
        return;
    }
    let Some(wanted) = Wanted::from_command(command) else {
        return;
    };
    if inherits_winner {
        ui.weak("The winning worktree is local.");
        if machine.is_some() && ui.link("Clear machine assignment").clicked() {
            *machine = None;
        }
        return;
    }
    // The step must not keep a machine that would run another model.
    let current = machine.as_deref().filter(|m| wanted.accepts(m));
    *machine = crate::flows::prepare::machine_picker(ui, current, (id, &wanted), show.machines)
        .map(Box::new);
}
