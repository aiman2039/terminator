//! The selected step's evidence and the actions that apply now.
use super::super::runs_view::Need;
use super::*;
use terminator_core::flow::RacerRun;

impl App {
    pub(super) fn step_detail(
        &mut self,
        ui: &mut egui::Ui,
        (run, page): (&Run, &Page),
        act: &mut Option<Act>,
    ) {
        let Some((id, step)) = page
            .selected
            .as_deref()
            .or_else(|| current_step(run))
            .and_then(|id| run.state.steps.get_key_value(id))
        else {
            return;
        };
        self.step_heading(ui, id, step);
        if let Some(remote) = &step.remote {
            ui.label(remote.summary());
            ui.monospace(&remote.target.folder);
            if let Some(path) = results::remote_file(&run.dir, remote)
                && ui.link("Open full reply").clicked()
            {
                *act = Some(Act::OpenResult(path));
            }
        }
        if !step.needs.is_empty() {
            if step.gate.is_some() {
                gate_results(ui, (run, page, &self.theme), step, act);
            } else {
                ui.weak(format!("After {}", step.needs.join(", ")));
            }
        }
        if let Some(job) = &step.job {
            page.data.show_job(ui, job, act);
        }
        outputs(ui, &step.outputs);
        for racer in &step.racers {
            racer_result(ui, (page, &self.theme), racer, act);
        }
        if !run.ended() && status::waits_for_user(step) {
            ui.add_space(8.0);
            self.need_card(
                ui,
                &Need {
                    run,
                    step: id,
                    state: step,
                },
                act,
            );
        } else if let Some(message) = &step.gate {
            ui.label(message);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            terminal_buttons(ui, step.session.as_deref(), act);
            if let Some(path) = &step.worktree_path
                && ui.button("Review changes").clicked()
            {
                *act = Some(Act::OpenDiff(path.clone()));
            }
            if status::can_retry(run, step)
                && appearance::primary_button(ui, "Retry step").clicked()
            {
                *act = Some(Act::Retry(run.dir.clone(), id.clone()));
            }
        });
        if status::can_retry(run, step) {
            ui.weak("Retry starts a new attempt. Completed steps keep their results.");
        }
        self.flow_step_mailbox(ui, (run, id, step), act);
    }

    fn step_heading(&self, ui: &mut egui::Ui, id: &str, step: &StepRun) {
        let style = status::step_style(step);
        ui.horizontal_wrapped(|ui| {
            status::status_icon(ui, style, style.color(&self.theme));
            ui.heading(id);
            ui.weak(mode(step));
        });
        ui.colored_label(style.color(&self.theme), style.label);
        if let Some(attempt) = status::attempt_label(step) {
            ui.weak(attempt);
        }
        if let Some(text) = &step.waits_for {
            ui.label(text);
        }
        if let Some(text) = status::stall(
            step,
            &self.state,
            terminator_core::now(),
            self.preferences.flow_stall_minutes,
        ) {
            ui.colored_label(ui.visuals().warn_fg_color, text);
        }
        if let Some(note) = &step.note {
            ui.label(note);
        }
        for label in super::super::gates::branch_labels(step) {
            ui.weak(label);
        }
    }

    pub(super) fn run_summary_ui(
        &mut self,
        ui: &mut egui::Ui,
        (run, page): (&Run, &Page),
        act: &mut Option<Act>,
    ) {
        ui.strong("Results");
        if run.gone {
            ui.weak("The runner stopped before it could finish.");
        }
        for id in &run.state.order {
            let Some(step) = run.state.steps.get(id) else {
                continue;
            };
            if step.note.is_none()
                && step.outputs.is_empty()
                && step.job.is_none()
                && step.gate.is_some()
            {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(id);
                ui.weak(status::step_style(step).label);
                if let Some(text) = &step.note {
                    ui.label(text);
                }
            });
            outputs(ui, &step.outputs);
            if let Some(job) = &step.job
                && job.result.is_some()
            {
                ui.collapsing(format!("{id} · Result"), |ui| {
                    page.data.show_job(ui, job, act)
                });
            }
        }
        let project = self
            .state
            .projects
            .iter()
            .find(|p| p.id == run.state.project);
        if let Some(project) = project {
            let context = self
                .context
                .as_ref()
                .filter(|ctx| ctx.cwd == project.path || ctx.root.as_ref() == Some(&project.path));
            let root = context
                .and_then(|ctx| ctx.root.as_ref())
                .unwrap_or(&project.path);
            if let Some(data) = context.filter(|ctx| ctx.root.is_some() && ctx.error.is_none()) {
                let title = format!("Current checkout · {} changed files", data.changes.len());
                ui.collapsing(title, |ui| {
                    for change in &data.changes {
                        let path = change.path.strip_prefix(root).unwrap_or(&change.path);
                        let stats = data
                            .stats
                            .get(&change.path)
                            .map_or_else(String::new, |(a, d)| format!("  +{a} −{d}"));
                        ui.monospace(format!("{}  {}{stats}", change.status, path.display()));
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                for (label, staged) in [
                    ("Review working changes", false),
                    ("Review staged changes", true),
                ] {
                    if ui.button(label).clicked() {
                        *act = Some(Act::ReviewChanges(root.clone(), staged));
                    }
                }
            });
            ui.weak("Current Git changes can include edits made outside this run.");
        }
        self.flow_review_checklist(ui, run, act);
    }
}

fn gate_results(
    ui: &mut egui::Ui,
    (run, page, theme): (&Run, &Page, &terminator_core::appearance::AppearanceConfig),
    gate: &StepRun,
    act: &mut Option<Act>,
) {
    for id in &gate.needs {
        let Some(step) = run.state.steps.get(id) else {
            continue;
        };
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.strong(format!("{id} · {}", status::step_style(step).label));
            if let Some(note) = &step.note {
                ui.label(note);
            }
            outputs(ui, &step.outputs);
            if let Some(job) = &step.job {
                page.data.show_job(ui, job, act);
            }
            for racer in &step.racers {
                racer_result(ui, (page, theme), racer, act);
            }
            ui.horizontal_wrapped(|ui| {
                terminal_buttons(ui, step.session.as_deref(), act);
                if let Some(path) = &step.worktree_path
                    && ui.button("Review changes").clicked()
                {
                    *act = Some(Act::OpenDiff(path.clone()));
                }
            });
        });
    }
}

fn racer_result(
    ui: &mut egui::Ui,
    (page, theme): (&Page, &terminator_core::appearance::AppearanceConfig),
    racer: &RacerRun,
    act: &mut Option<Act>,
) {
    ui.separator();
    let status_color = status::status_tone(racer.status).color(theme);
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Racer {} · {}", racer.index, racer.worktree));
        status::chip(ui, racer.status.label(), status_color);
    });
    if let Some(note) = &racer.note {
        ui.label(note);
    }
    if let Some(job) = &racer.job {
        page.data.show_job(ui, job, act);
    }
    outputs(ui, &racer.outputs);
    ui.horizontal_wrapped(|ui| {
        terminal_buttons(ui, racer.session.as_deref(), act);
        if let Some(path) = &racer.worktree_path
            && ui.button("Review changes").clicked()
        {
            *act = Some(Act::OpenDiff(path.clone()));
        }
    });
}

fn outputs(ui: &mut egui::Ui, paths: &[String]) {
    for path in paths {
        ui.monospace(path);
    }
}

fn terminal_buttons(ui: &mut egui::Ui, session: Option<&str>, act: &mut Option<Act>) {
    let Some(sid) = session else { return };
    if ui.button("View terminal").clicked() {
        *act = Some(Act::Go(sid.into()));
    }
    if ui.button("Peek").clicked() {
        *act = Some(Act::Peek(sid.into()));
    }
}
