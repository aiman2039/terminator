//! Review a saved flow before the explicit Run click.
use super::{LoadedFlows, prepare::Preparation};
use crate::*;
use terminator_core::flow::{Input, inputs::value_ok};

/// One field of the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) required: bool,
    pub(crate) value: String,
}

/// The open form. GUI memory only.
pub(crate) struct InputsForm {
    pub(crate) loaded: LoadedFlows,
    pub(crate) file: String,
    pub(super) preparation: Preparation,
    pub(crate) fields: Vec<Field>,
}

impl InputsForm {
    pub(crate) fn new(loaded: LoadedFlows, file: &str, inputs: &[(String, Input)]) -> Self {
        let fields = inputs
            .iter()
            .map(|(name, input)| Field {
                name: name.clone(),
                description: input.description.clone(),
                required: input.required(),
                value: input.default.clone().unwrap_or_default(),
            })
            .collect();
        Self {
            loaded,
            file: file.to_owned(),
            preparation: Preparation::default(),
            fields,
        }
    }

    /// Why Run is off: a required input that is empty, or a value with a
    /// control character.
    pub(crate) fn problem(&self) -> Option<String> {
        self.fields.iter().find_map(|field| {
            if field.required && field.value.trim().is_empty() {
                Some(format!("{} is required", field.name))
            } else if !value_ok(&field.value) {
                if field.value.chars().any(char::is_control) {
                    Some(format!("{} has a control character", field.name))
                } else {
                    Some(format!("{} is too long", field.name))
                }
            } else {
                None
            }
        })
    }

    pub(crate) fn values(&self) -> Vec<(String, String)> {
        self.fields
            .iter()
            .map(|field| (field.name.clone(), field.value.clone()))
            .collect()
    }
}

/// "issue=42 · branch=main": a run's input values on one line.
pub(crate) fn inputs_line(values: &std::collections::BTreeMap<String, String>) -> String {
    values
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Width of the form's fields.
const WIDTH: f32 = 476.0;

impl App {
    /// Both the picker and editor use this review, even without inputs.
    pub(crate) fn request_flow_run(
        &mut self,
        loaded: &LoadedFlows,
        file: &str,
        inputs: &[(String, Input)],
    ) {
        if self.lsp.trust_answer(&loaded.root) == Some(false) {
            self.info = Some("This project is not trusted; its flows stay off.".into());
            return;
        }
        if !self.flow_run_waits_for_save(loaded, file) {
            self.flows.inputs_form = Some(InputsForm::new(loaded.clone(), file, inputs));
        }
    }

    /// The form window, at the click. Run starts the run; Cancel, Esc or
    /// the close button start nothing.
    pub(crate) fn flow_inputs_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.flows.inputs_form.take() else {
            return;
        };
        self.poll_remote_agents(ctx);
        let mut open = true;
        let mut run = false;
        let mut cancel = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let title = "Review flow";
        self.popups
            .window(ctx, title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .auto_sized()
            .show(ctx, |ui| {
                ui.set_width(WIDTH.min((ctx.content_rect().width() - 48.0).max(180.0)));
                (run, cancel) = inputs_body(ui, &mut form, cancel, self);
            });
        if run && open && !cancel && form.problem().is_none() {
            let values = form.values();
            let machines = &form.preparation.assignments;
            if machines.targets.is_empty() {
                self.run_flow_with(&form.loaded, &form.file, &values);
            } else if let Ok(json) = serde_json::to_string(machines) {
                self.run_assigned_flow((&form.loaded, &form.file), &values, Some(json));
            } else {
                self.info = Some("Could not save the machine assignments.".into());
            }
        } else if open && !cancel {
            self.flows.inputs_form = Some(form);
        }
    }
}

/// The fields and the footer. Gives (Run, Cancel).
fn inputs_body(ui: &mut egui::Ui, form: &mut InputsForm, cancel: bool, app: &App) -> (bool, bool) {
    let subtitle = form
        .loaded
        .files
        .iter()
        .find(|candidate| candidate.file == form.file)
        .and_then(|candidate| candidate.plugin.as_ref())
        .map_or_else(
            || format!("{}.toml", form.file),
            |(id, name)| format!("Plugin {id} · {name}"),
        );
    ui.label(
        egui::RichText::new(subtitle)
            .size(appearance::FONT_CAPTION)
            .weak(),
    );
    ui.add_space(6.0);
    let mut problem = None;
    egui::ScrollArea::vertical()
        .id_salt((&form.loaded.project, &form.file))
        .max_height((ui.ctx().content_rect().height() - 200.0).max(48.0))
        .show(ui, |ui| {
            for field in &mut form.fields {
                let mark = if field.required { " *" } else { "" };
                ui.label(
                    egui::RichText::new(format!("{}{mark}", field.name))
                        .size(appearance::FONT_SMALL)
                        .strong(),
                );
                if let Some(text) = &field.description {
                    ui.label(
                        egui::RichText::new(text)
                            .size(appearance::FONT_CAPTION)
                            .weak(),
                    );
                }
                let hint = if field.required {
                    "Required"
                } else {
                    "Optional"
                };
                ui.add(
                    appearance::singleline(&mut field.value)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
                ui.add_space(6.0);
            }
            problem = form.problem();
            if problem.is_none() {
                let values = form.values();
                problem = form
                    .preparation
                    .show(ui, app, (&form.loaded, &form.file, values));
            }
        });
    let text = problem
        .clone()
        .unwrap_or_else(|| "Run starts the listed commands and sends their prompts.".into());
    ui.label(
        egui::RichText::new(text)
            .size(appearance::FONT_CAPTION)
            .weak(),
    );
    ui.add_space(8.0);
    let (mut run, mut stop) = (false, cancel);
    appearance::footer_row(ui, |ui| {
        ui.add_enabled_ui(problem.is_none(), |ui| {
            let button = appearance::primary_button(ui, "Run");
            let button = match &problem {
                Some(why) => button.on_disabled_hover_text(why),
                None => button.on_hover_text("Start the run with these values"),
            };
            run = button.clicked();
        });
        stop |= appearance::secondary_button(ui, "Cancel").clicked();
    });
    (run, stop)
}
