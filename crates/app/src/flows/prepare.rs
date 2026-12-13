//! Read-only checks of the saved flow and its actual input values.
use crate::*;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use terminator_core::{
    agents,
    flow::{self, StepKind, job},
};

type Values = Vec<(String, String)>;
type Review = Result<Vec<Row>, String>;

struct Row {
    title: String,
    detail: String,
    warning: Option<String>,
    hook: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct Preparation {
    values: Option<Values>,
    changed: Option<Instant>,
    reading: Option<Receiver<Review>>,
    review: Option<Review>,
}

impl Preparation {
    fn poll(&mut self, (root, file): (&Path, &str), values: Values) {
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
                let _ = tx.send(review(&root, &file, &values));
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
        (root, file, values): (&Path, &str, Values),
    ) -> Option<String> {
        self.poll((root, file), values);
        let Some(review) = &self.review else {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            return Some("Checking the saved flow…".into());
        };
        let rows = match review {
            Ok(rows) => rows,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return Some("Correct the flow and reopen this window.".into());
            }
        };
        ui.separator();
        ui.strong("Steps and checks");
        ui.weak(root.display().to_string());
        for row in rows {
            ui.add_space(5.0);
            ui.strong(&row.title);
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
        None
    }
}

fn review(root: &Path, file: &str, values: &Values) -> Review {
    let flow = flow::files::load(root, file).map_err(|e| e.to_string())?;
    let inputs = flow.input_values(values).map_err(|e| e.to_string())?;
    let flow = flow.with_values(&inputs).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    if let Some(rules) = flow.rules {
        rows.push(Row {
            title: "Flow rules".into(),
            detail: rules,
            warning: None,
            hook: None,
        });
    }
    for step in flow.steps {
        match step.kind {
            StepKind::Gate { message, .. } => rows.push(Row {
                title: format!("{} · Approval", step.id),
                detail: message,
                warning: None,
                hook: None,
            }),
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
                    let cmd = flow::race::fill_runtime(&command, agent.as_deref(), port, true)?;
                    let mut row = command_row(&step.id, &cmd, prompt.is_some());
                    if let Some(name) = name {
                        row.title.push_str(&format!(" · Worktree {name}"));
                    } else {
                        check_folder(&mut row, root, cwd.as_deref());
                    }
                    if let Some(prompt) = &prompt {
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
    }
    Ok(rows)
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
    fn review_uses_the_saved_steps_and_the_runners_mode() {
        let project = super::super::tests::project_with_flows();
        let rows = review(project.path(), "build", &Vec::new()).unwrap();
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
}
