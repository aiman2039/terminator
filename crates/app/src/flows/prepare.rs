//! Read-only checks of the saved flow and its actual input values.
use crate::*;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use terminator_core::{
    agents,
    flow::{
        self, StepKind, job,
        machines::{self, Assignments, Wanted},
    },
    remote::agent::Target,
};

type Values = Vec<(String, String)>;
type Review = Result<Checked, String>;

struct Checked {
    flow: flow::Flow,
    head: Option<String>,
    rows: Vec<Row>,
    digest: String,
}

struct Row {
    machine: Option<(String, Wanted)>,
    title: String,
    detail: String,
    warning: Option<String>,
    hook: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct Preparation {
    pub(super) assignments: Assignments,
    values: Option<Values>,
    changed: Option<Instant>,
    reading: Option<Receiver<Review>>,
    review: Option<Review>,
}

impl Preparation {
    fn poll(
        &mut self,
        (root, file): (&Path, &str),
        plugin_flow: Option<Result<flow::Flow, String>>,
        values: Values,
    ) {
        if self.values.as_ref() != Some(&values) {
            self.changed = self.values.is_some().then(Instant::now);
            self.values = Some(values.clone());
            self.review = None;
            self.reading = None;
        }
        if self.review.is_some()
            || self
                .changed
                .is_some_and(|at| at.elapsed() < Duration::from_millis(200))
        {
            return;
        }
        if let Some(rx) = &self.reading {
            self.review = match rx.try_recv() {
                Ok(review) => Some(review),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("Could not finish the checks.".into())),
            };
            return;
        }
        let (tx, rx) = channel();
        let (root, file) = (root.to_owned(), file.to_owned());
        if std::thread::Builder::new()
            .name("flow-prepare".into())
            .spawn(move || {
                let _ = tx.send(review_with(&root, &file, plugin_flow, &values));
            })
            .is_ok()
        {
            self.reading = Some(rx);
        } else {
            self.review = Some(Err("Could not check the flow.".into()));
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &App,
        (loaded, file, values): (&super::LoadedFlows, &str, Values),
    ) -> Option<String> {
        let root = loaded.root.as_path();
        let is_plugin = loaded
            .files
            .iter()
            .any(|candidate| candidate.file == file && candidate.plugin.is_some());
        let plugin_flow = if is_plugin {
            Some(
                app.plugin_flow(loaded, file)
                    .ok_or_else(|| "This plugin flow is no longer enabled.".into()),
            )
        } else {
            None
        };
        self.poll((root, file), plugin_flow, values);
        let Some(review) = &self.review else {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            return Some("Checking the saved flow…".into());
        };
        let checked = match review {
            Ok(rows) => rows,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return Some("Correct the flow and reopen this window.".into());
            }
        };
        ui.separator();
        ui.strong("Steps and checks");
        ui.weak(root.display().to_string());
        let targets = app.verified_machines();
        self.assignments.digest.clone_from(&checked.digest);
        for row in &checked.rows {
            show_row(ui, (app, &targets), &mut self.assignments, row);
        }
        if !self.assignments.targets.is_empty() {
            ui.weak("Only this run uses these machines. Remote agents receive their prompts, flow rules and prior step results.");
            if ui.link("Clear machine assignments").clicked() {
                self.assignments.targets.clear();
                return Some("Review the local steps.".into());
            }
        }
        if self
            .assignments
            .targets
            .values()
            .any(|t| !targets.contains(t))
        {
            return Some(
                "Remote agent unavailable. Check the original session in SSH Hosts.".into(),
            );
        }
        self.assignments
            .validate(&checked.flow, checked.head.as_deref().unwrap_or_default())
            .err()
    }
}

fn show_row(
    ui: &mut egui::Ui,
    (app, targets): (&App, &[Target]),
    assignments: &mut Assignments,
    row: &Row,
) {
    ui.add_space(5.0);
    if let Some((step, wanted)) = &row.machine {
        let current = assignments.targets.get(step);
        if let Some(target) = machine_picker(ui, current, (step, wanted), targets) {
            assignments.targets.insert(step.clone(), target);
            ui.label(&row.detail);
            return;
        }
        assignments.targets.remove(step);
    } else {
        ui.strong(&row.title);
    }
    ui.label(&row.detail);
    if let Some(warning) = &row.warning {
        ui.colored_label(ui.visuals().warn_fg_color, warning);
    }
    if let Some(agent) = row.hook {
        match app.hook_status.get(agent) {
            Some(true) => {
                ui.weak("Hooks installed");
            }
            value => {
                let note = if value.is_some() {
                    "Hooks missing"
                } else {
                    "Hooks unverified"
                };
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{note}. Install hooks in Settings or send a flow report."),
                );
            }
        }
    }
}

pub(super) fn machine_picker(
    ui: &mut egui::Ui,
    current: Option<&Target>,
    (step, wanted): (&str, &Wanted),
    targets: &[Target],
) -> Option<Target> {
    let mut selected = current.cloned();
    let name = |t: &Target| format!("{} · {:.8}", t.host, t.session);
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("{step} · {}", wanted.label()));
        ui.label("Machine");
        egui::ComboBox::from_id_salt(("flow-machine", step))
            .selected_text(selected.as_ref().map_or_else(|| "Local".into(), name))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, None, "Local");
                let mut any = false;
                for target in targets.iter().filter(|t| wanted.accepts(t)) {
                    any = true;
                    ui.selectable_value(&mut selected, Some(target.clone()), name(target));
                }
                if !any {
                    ui.weak(format!(
                        "Start and verify {} in SSH Hosts first.",
                        wanted.label()
                    ));
                }
            });
    });
    if let Some(t) = &selected {
        ui.weak(format!(
            "{} · {} · Base {:.10}",
            t.transport.label(),
            t.folder,
            t.head
        ));
    }
    selected
}

#[cfg(test)]
fn review(root: &Path, file: &str, values: &Values) -> Review {
    review_with(root, file, None, values)
}

fn review_with(
    root: &Path,
    file: &str,
    plugin_flow: Option<Result<flow::Flow, String>>,
    values: &Values,
) -> Review {
    let flow = match plugin_flow {
        Some(result) => result?,
        None => flow::files::load(root, file).map_err(|e| e.to_string())?,
    };
    let inputs = flow.input_values(values).map_err(|e| e.to_string())?;
    let flow = flow.with_values(&inputs).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    if let Some(rules) = flow.rules.clone() {
        rows.push(text_row("Flow rules".into(), rules));
    }
    for step in &flow.steps {
        push_step_rows(root, &flow, step, &mut rows)?;
    }
    for obj in &flow.objectives {
        let detail = obj
            .command
            .clone()
            .unwrap_or_else(|| "manual check".to_owned());
        rows.push(text_row(format!("Objective · {}", obj.label), detail));
    }
    let digest = machines::digest(&flow)?;
    let head = rows
        .iter()
        .any(|row| row.machine.is_some())
        .then(|| terminator_core::worktrees::resolve_start(root, "HEAD").ok())
        .flatten();
    Ok(Checked {
        flow,
        head,
        rows,
        digest,
    })
}

fn push_step_rows(
    root: &Path,
    flow: &flow::Flow,
    step: &flow::Step,
    rows: &mut Vec<Row>,
) -> Result<(), String> {
    let wanted =
        machines::wanted(&step.kind).filter(|_| !machines::inherits_winner(flow, &step.id));
    match &step.kind {
        StepKind::Gate { message, .. } => {
            rows.push(text_row(format!("{} · Approval", step.id), message.clone()));
        }
        StepKind::Command {
            command,
            prompt,
            cwd,
            worktree,
            race,
        } => {
            let entries = race
                .as_ref()
                .map_or_else(|| vec![None], flow::Race::entries);
            for (i, agent) in entries.iter().enumerate() {
                let num = u32::try_from(i.saturating_add(1)).unwrap_or(1);
                let name = worktree.as_ref().map(|base| {
                    if race.is_some() {
                        flow::Race::worktree_name(base, num)
                    } else {
                        base.clone()
                    }
                });
                let port = name.as_deref().map(|wt| flow::worktree_port(root, wt));
                let cmd = flow::race::fill_runtime(command, agent.as_deref(), port, true)?;
                let mut row = command_row(&step.id, &cmd, prompt.is_some());
                row.machine = wanted.clone().map(|w| (step.id.clone(), w));
                if let Some(name) = name {
                    row.title.push_str(&format!(" · Worktree {name}"));
                } else {
                    check_folder(&mut row, root, cwd.as_deref());
                }
                if let Some(prompt) = prompt {
                    row.detail.push('\n');
                    row.detail.push_str(&flow::race::fill_runtime(
                        prompt,
                        agent.as_deref(),
                        port,
                        false,
                    )?);
                }
                rows.push(row);
            }
        }
    }
    Ok(())
}

fn text_row(title: String, detail: String) -> Row {
    Row {
        machine: None,
        title,
        detail,
        warning: None,
        hook: None,
    }
}

fn check_folder(row: &mut Row, root: &Path, cwd: Option<&str>) {
    let dir = cwd.map_or_else(|| root.to_owned(), |p| root.join(p));
    if cwd.is_some() {
        row.title.push_str(&format!(" · {}", dir.display()));
    }
    if !dir.is_dir() {
        row.detail
            .push_str(&format!(" · Folder missing: {}", dir.display()));
    } else if std::fs::metadata(&dir).is_ok_and(|m| m.permissions().readonly()) {
        row.detail.push_str(" · Folder is read-only");
    }
}

fn command_row(id: &str, command: &str, prompt: bool) -> Row {
    let agent = job::agent_program(command);
    let kind = agent.as_ref().map(|(kind, _)| *kind);
    let background = job::headless_claude(command, prompt).is_some();
    let mode = if background { "Background" } else { "Terminal" };
    let title = format!(
        "{id} · {} · {mode}",
        kind.map_or("Shell", agents::display_name)
    );
    let mut warning = None;
    if let Some((_, program)) = agent {
        if terminator_core::find_executable(&program).is_none() {
            warning = Some(format!(
                "Cannot find {program}. Check its path and execute permission."
            ));
        }
    } else {
        warning = Some("This command needs a hook or an explicit flow report.".into());
    }
    let detail = if background {
        format!("{command}\nNo permission prompts. Check the agent’s file access before you run.")
    } else {
        command.to_owned()
    };
    Row {
        machine: None,
        title,
        detail,
        warning,
        hook: kind.filter(|_| !background),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_asks_for_a_machine_with_the_model_of_the_step() {
        let project = super::super::tests::project_with_flows();
        let file = flow::files::path_of(project.path(), "models").unwrap();
        let step = |id: &str, command: &str| {
            format!("[[step]]\nid = \"{id}\"\ncommand = \"{command}\"\nprompt = \"Do it\"\n")
        };
        let text = format!(
            "version = 1\nname = \"Models\"\n{}{}",
            step("plain", "codex"),
            step("model", "codex --model x")
        );
        std::fs::write(file, text).unwrap();
        let rows = review(project.path(), "models", &Vec::new()).unwrap().rows;
        let label = |row: &Row| row.machine.as_ref().map(|(_, wanted)| wanted.label());
        assert_eq!(label(&rows[0]).as_deref(), Some("codex"));
        assert_eq!(label(&rows[1]).as_deref(), Some("codex · x"));
        assert!(rows[1].detail.starts_with("codex --model x"));
    }

    #[test]
    fn review_uses_the_saved_steps_and_the_runners_mode() {
        let project = super::super::tests::project_with_flows();
        let rows = review(project.path(), "build", &Vec::new()).unwrap().rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].hook, Some("claude"));
        assert_eq!(rows[1].detail, "Good?");
        assert!(review(project.path(), "broken", &Vec::new()).is_err());
        assert!(
            review(
                project.path(),
                "build",
                &vec![("unknown".into(), "bad".into())]
            )
            .is_err()
        );
        for (command, prompt) in [("claude", true), ("claude --print 'write tests'", false)] {
            let row = command_row("one", command, prompt);
            assert!(row.title.contains("Background"));
            assert!(row.hook.is_none());
        }
        assert_eq!(command_row("two", "codex", true).hook, Some("codex"));
    }

    #[test]
    fn review_lists_declared_objectives() {
        let project = super::super::tests::project_with_flows();
        let file = flow::files::path_of(project.path(), "checked").unwrap();
        let text = concat!(
            "version = 1\nname = \"Checked\"\n",
            "[[step]]\nid = \"s\"\ncommand = \"claude\"\n",
            "[[objectives]]\nlabel = \"Tests pass\"\ncommand = \"cargo test\"\n",
            "[[objectives]]\nlabel = \"QA sign-off\"\nmanual = true\n",
        );
        std::fs::write(file, text).unwrap();
        let rows = review(project.path(), "checked", &Vec::new()).unwrap().rows;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].title, "Objective · Tests pass");
        assert_eq!(rows[1].detail, "cargo test");
        assert_eq!(rows[2].title, "Objective · QA sign-off");
        assert_eq!(rows[2].detail, "manual check");
    }
}
