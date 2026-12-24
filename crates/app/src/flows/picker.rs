//! The Run flow window and the "Flows" section of the Flows tool window:
//! the project's flow files with Run and Edit, and New flow. New flow and
//! Edit open the native flow editor. Making or editing a flow needs no
//! trust answer; Run does, and only an explicit click runs.
use super::LoadedFlows;
use super::panel::{Act, ROW_HEIGHT, section_title};
use super::status::Tone;
use crate::*;

fn run_refusal(valid: bool, trusted: bool, busy: bool) -> Option<&'static str> {
    if !valid {
        Some("Correct the flow first")
    } else if !trusted {
        Some("Trust the project first")
    } else if busy {
        Some("This flow is starting or running.")
    } else {
        None
    }
}

impl App {
    /// The tool window's flow files: Edit and Run on each, the trust
    /// question inline above them, and New flow. A broken file shows red
    /// with its error.
    pub(super) fn flow_files_section(
        &mut self,
        ui: &mut egui::Ui,
        runs: &[super::Run],
        act: &mut Option<Act>,
    ) {
        let Some(loaded) = self.tool_flows().cloned() else {
            section_title(ui, "Flows", 0);
            ui.weak("Reading flow files…");
            return;
        };
        section_title(ui, "Flows", loaded.files.len());
        let answer = self.lsp.trust_answer(&loaded.root);
        if let Some(trusted) = flow_trust_bar(ui, &loaded, answer) {
            *act = Some(Act::Trust(trusted));
        }
        for file in &loaded.files {
            let busy = self.flows.busy(&loaded, &file.file, runs);
            self.flow_file_row(
                ui,
                (
                    file,
                    run_refusal(file.flow.is_ok(), answer != Some(false), busy),
                ),
                act,
            );
        }
        let new = appearance::row(appearance::RowInput {
            ui,
            label: "New flow…",
            icon: "Plus",
            selected: false,
            height: ROW_HEIGHT,
            trailing: "",
            tint: Tone::Dim.color(&self.theme),
        })
        .on_hover_text("Name a new flow, then make it in the flow editor");
        if new.clicked() {
            *act = Some(Act::NewFlow);
        }
    }

    /// One flow file: its name and step count, or the file name and its
    /// error in red; Edit, and Run once the project is `trusted`.
    fn flow_file_row(
        &self,
        ui: &mut egui::Ui,
        (file, refusal): (&super::FlowFile, Option<&str>),
        act: &mut Option<Act>,
    ) {
        let failed = Tone::Failed.color(&self.theme);
        let (label, trailing, icon, tint) = match &file.flow {
            Ok((name, steps)) => {
                let steps = appearance::count_noun(*steps, "step");
                let text = appearance::color(&self.theme.text);
                let dim = Tone::Dim.color(&self.theme);
                (name.clone(), steps, ("Workflow", dim), text)
            }
            // The error goes on its own line below: a trailing text that
            // does not fit would not show.
            Err(_) => (
                file.file.clone(),
                String::new(),
                ("CircleAlert", failed),
                failed,
            ),
        };
        let hover = match (&file.flow, &file.plugin) {
            (Ok(_), Some((id, name))) => format!("Plugin {id} · {name}"),
            (Ok(_), None) => format!("{}.toml", file.file),
            (Err(error), _) => format!("{}.toml: {error}", file.file),
        };
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(refusal.is_none(), |ui| {
                    let run = appearance::sidebar_action(ui, "Play", "Run this flow")
                        .on_disabled_hover_text(refusal.unwrap_or_default());
                    if run.clicked() {
                        *act = Some(Act::Run(file.file.clone()));
                    }
                });
                if file.plugin.is_none() {
                    let edit = "Open the flow in the flow editor";
                    if appearance::sidebar_action(ui, "Pencil", edit).clicked() {
                        *act = Some(Act::Edit(file.file.clone()));
                    }
                }
                appearance::status_row(appearance::StatusRowInput {
                    row: appearance::RowInput {
                        ui,
                        label: &label,
                        icon: icon.0,
                        selected: false,
                        height: ROW_HEIGHT,
                        trailing: &trailing,
                        tint,
                    },
                    icon_tint: icon.1,
                    spin: false,
                })
                .on_hover_text(hover.clone());
            });
        });
        if let Err(error) = &file.flow {
            ui.horizontal(|ui| {
                ui.add_space(26.0);
                let first = error.lines().next().unwrap_or_default();
                let text = egui::RichText::new(first)
                    .size(appearance::FONT_CAPTION)
                    .color(failed);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(hover);
            });
        }
    }
}

/// One click in the Flows window.
enum Pick {
    Run(usize),
    Edit(usize),
    New,
    Trust(bool),
}

impl App {
    /// The Flows window.
    pub(crate) fn flow_dialog(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "test-support")]
        self.fixture_flow_editor();
        if self.flows.open || !self.flows.starting.is_empty() {
            self.poll_flow_runs(ctx);
        }
        self.flow_cancel_dialog(ctx);
        self.flow_inputs_dialog(ctx);
        if !self.flows.open {
            return;
        }
        if let Some(receiver) = &self.flows.loading
            && let Ok(loaded) = receiver.try_recv()
        {
            self.flows.loading = None;
            self.flows.loaded = Some(loaded);
        }
        let mut open = true;
        let pick = self.run_flow_window(ctx, &mut open);
        if self.flows.loading.is_some() {
            ctx.request_repaint();
        }
        let loaded = self.flows.loaded.clone().unwrap_or_default();
        match pick {
            Some(Pick::Trust(trusted)) => self.answer_task_trust(&loaded.root, trusted),
            Some(Pick::Run(index)) => {
                if let Some(file) = loaded.files.get(index) {
                    self.request_flow_run(&loaded, &file.file, &file.inputs);
                    open = false;
                }
            }
            Some(Pick::Edit(index)) => {
                if let Some(file) = loaded.files.get(index) {
                    self.open_flow_tab(&loaded.project, &loaded.root, &file.file);
                    open = false;
                }
            }
            Some(Pick::New) => {
                let name = std::mem::take(&mut self.flows.new_name);
                // A refused name stays in the field.
                if self.open_flow_tab(&loaded.project, &loaded.root, &name) {
                    open = false;
                } else {
                    self.flows.new_name = name;
                }
            }
            None => {}
        }
        self.flows.open = open;
    }

    /// The Run flow window. It opens at the click, or centered on the
    /// focused pane after a key (`Popups::window`), and stays inside the
    /// app window: when its list does not fit below its top, it moves up,
    /// and what still does not fit scrolls in it.
    fn run_flow_window(&mut self, ctx: &egui::Context, open: &mut bool) -> Option<Pick> {
        let mut pick = None;
        let mut name = std::mem::take(&mut self.flows.new_name);
        let bounds = ctx.content_rect();
        let max_height = (bounds.height() - 96.0).max(160.0);
        let mut window = self
            .popups
            .window(ctx, "Run flow")
            .open(open)
            .collapsible(false)
            // Sized by its content, not egui's default window height.
            .auto_sized();
        if let Some(top) = self.flows.picker_top.take() {
            window = window.movable(false).current_pos(top);
        }
        let shown = window.show(ctx, |ui| {
            ui.set_width(WIDTH);
            let Some(loaded) = &self.flows.loaded else {
                ui.weak("Reading flow files…");
                return None;
            };
            let answer = self.lsp.trust_answer(&loaded.root);
            let scroll = egui::ScrollArea::vertical()
                .max_height(max_height)
                .show(ui, |ui| {
                    pick = flow_trust_bar(ui, loaded, answer)
                        .map(Pick::Trust)
                        .or(flow_rows(ui, loaded, answer, &self.flows))
                        .or(new_flow_row(ui, &mut name));
                });
            Some(scroll.content_size.y - scroll.inner_rect.height())
        });
        self.flows.new_name = name;
        // Hidden rows: move the window up by as much, inside the app window.
        if let Some(shown) = shown
            && let Some(Some(hidden)) = shown.inner
            && hidden > 1.0
        {
            let rect = shown.response.rect;
            let top = (rect.top() - hidden).max(bounds.top() + 8.0);
            if top < rect.top() - 0.5 {
                self.flows.picker_top = Some(egui::pos2(rect.left(), top));
                ctx.request_repaint();
            }
        }
        pick
    }

    /// Test builds only: `TERMINATOR_FIXTURE_FLOW_EDITOR=NAME` opens the
    /// editor with flow NAME (or a new flow) of the selected project one
    /// time, so a fixture can look at the page without a click.
    #[cfg(feature = "test-support")]
    fn fixture_flow_editor(&mut self) {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let Ok(name) = std::env::var("TERMINATOR_FIXTURE_FLOW_EDITOR") else {
            return;
        };
        let Some(project) = self.selected_project() else {
            return;
        };
        let (id, root) = (project.id.clone(), project.path.clone());
        if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        self.open_flow_tab(&id, &root, &name);
        // `TERMINATOR_FIXTURE_FLOW_WINDOW` also opens the Flows window.
        if std::env::var_os("TERMINATOR_FIXTURE_FLOW_WINDOW").is_some() {
            self.open_flow_picker();
        }
        // `TERMINATOR_FIXTURE_FLOW_INPUTS` opens the Run inputs form of the
        // flow, as a Run click does. It runs nothing.
        if std::env::var_os("TERMINATOR_FIXTURE_FLOW_INPUTS").is_some() {
            let loaded = super::load_flows(id, root);
            if let Some(flow) = loaded.files.iter().find(|file| file.file == name) {
                let form = super::inputs_form::InputsForm::new(loaded.clone(), &name, &flow.inputs);
                self.flows.inputs_form = Some(form);
            }
        }
    }
}

/// Trust question for a project's flow files. Returns the clicked answer.
pub(super) fn flow_trust_bar(
    ui: &mut egui::Ui,
    loaded: &LoadedFlows,
    answer: Option<bool>,
) -> Option<bool> {
    // A project is trusted until the user says no: Run is the consent.
    if loaded.files.is_empty() || answer != Some(false) {
        return None;
    }
    settings_controls::description_line(ui, "This project is not trusted, so its flows stay off.");
    appearance::primary_button(ui, "Trust project")
        .clicked()
        .then_some(true)
}

/// One row per flow file with Run and Edit. Returns the clicked button.
fn flow_rows(
    ui: &mut egui::Ui,
    loaded: &LoadedFlows,
    answer: Option<bool>,
    flows: &super::FlowsState,
) -> Option<Pick> {
    if loaded.files.is_empty() {
        settings_controls::description_line(
            ui,
            "No flows in this project. Make one below: it opens in the flow editor, where \
             you add steps and gates and connect them in the order that they run.",
        );
        return None;
    }
    let mut clicked = None;
    section(ui, "Flows of this project");
    for (index, file) in loaded.files.iter().enumerate() {
        let refusal = run_refusal(
            file.flow.is_ok(),
            answer != Some(false),
            flows.busy(loaded, &file.file, &flows.runs),
        );
        // One card per flow: the name and the file on the left, Edit and
        // the main action Run on the right.
        row_card(ui, |ui| {
            ui.vertical(|ui| {
                // A long error wraps; it does not push the buttons out.
                ui.set_max_width(WIDTH - 190.0);
                match &file.flow {
                    Ok((name, steps)) => {
                        ui.strong(name);
                        let about = match &file.plugin {
                            Some((id, _)) => format!("Plugin {id} · {steps} steps"),
                            None => format!("{}.toml · {steps} steps", file.file),
                        };
                        ui.label(egui::RichText::new(about).small().weak());
                    }
                    Err(error) => {
                        ui.strong(&file.file);
                        let first = error.lines().next().unwrap_or_default();
                        ui.colored_label(ui.visuals().error_fg_color, first)
                            .on_hover_text(error);
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(refusal.is_none(), |ui| {
                    let tip =
                        refusal.unwrap_or("Review this flow before starting it in a run tab.");
                    let run = appearance::primary_button(ui, "Run")
                        .on_hover_text(tip)
                        .on_disabled_hover_text(tip);
                    if run.clicked() {
                        clicked = Some(Pick::Run(index));
                    }
                });
                // A plugin flow is read-only here: no Edit.
                if file.plugin.is_none()
                    && appearance::secondary_button(ui, "Edit")
                        .on_hover_text("Open the flow in the flow editor")
                        .clicked()
                {
                    clicked = Some(Pick::Edit(index));
                }
            });
        });
        ui.add_space(6.0);
    }
    clicked
}

/// Width of the window's contents: fixed, so a row's buttons can be at
/// its right end.
const WIDTH: f32 = 460.0;

/// The small heading of a part of the window.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).small().weak());
    ui.add_space(2.0);
}

/// One row as a card on the whole width.
fn row_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(appearance::RADIUS_MEDIUM)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(WIDTH - 24.0);
            ui.horizontal(add);
        });
}

/// The name field and the Create button.
fn new_flow_row(ui: &mut egui::Ui, name: &mut String) -> Option<Pick> {
    ui.add_space(8.0);
    section(ui, "New flow");
    let mut pick = None;
    row_card(ui, |ui| {
        let field = ui.add(
            appearance::singleline(name)
                .desired_width(WIDTH - 130.0)
                .hint_text("Name, for example feature"),
        );
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let made = ui
                .button("Create")
                .on_hover_text("Open the flow editor with a new flow")
                .clicked();
            if (made || entered) && !name.trim().is_empty() {
                pick = Some(Pick::New);
            }
        });
    });
    pick
}
