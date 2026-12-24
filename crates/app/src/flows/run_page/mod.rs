//! A workspace tab identifies one existing run directory. Restoring the
//! layout never launches a process or sends a command.
mod details;
pub(super) mod results;
#[cfg(test)]
mod tests;

use super::{Run, panel::Act, status};
use crate::{document_view::DocumentKind, *};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use terminator_core::flow::{RUN_DIR, StepRun, StepStatus, control};

#[derive(Default)]
pub(super) struct Pages {
    pub(super) failed: HashMap<String, String>,
    entries: HashMap<PathBuf, Page>,
}

impl Pages {
    pub(super) fn open_dirs(&self, data: &Path) -> Vec<PathBuf> {
        let root = data.join(RUN_DIR);
        self.entries
            .iter()
            .filter(|(p, page)| {
                p.parent() == Some(&root)
                    && page
                        .seen
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
            })
            .map(|(p, _)| p.clone())
            .collect()
    }
}

#[derive(Default)]
struct Page {
    // Follow the next actionable step until the user selects a step.
    selected: Option<String>,
    data: results::Data,
    seen: Option<Instant>,
}

impl App {
    pub(super) fn open_flow_run_tab(&mut self, project: &str, dir: PathBuf) {
        if !self.project_available(project) {
            return;
        }
        self.hide_center_overlay();
        let origin = self
            .active_session
            .as_ref()
            .map(|sid| Tab::Terminal(sid.clone()));
        let after = self.editor_target(project, origin.as_ref(), None);
        let tab = Tab::Document {
            path: dir,
            kind: DocumentKind::Run,
        };
        let _ = self
            .update_tx
            .send(Update::OpenDocument(project.into(), tab, after));
    }

    pub(crate) fn flow_run_title(&self, path: &Path) -> String {
        let id = control::run_name(path);
        let tag = id.rsplit('-').next().unwrap_or(&id);
        self.flows.runs.iter().find(|r| r.dir == path).map_or_else(
            || format!("Run · {id}"),
            |r| format!("{} · {tag}", r.state.flow),
        )
    }

    pub(crate) fn flow_run_view(&mut self, ui: &mut egui::Ui, path: &Path) {
        if path
            .parent()
            .is_none_or(|parent| parent != self.paths.data.join(RUN_DIR))
            || !super::files::plain_name(&control::run_name(path))
        {
            ui.weak("Invalid run folder.");
            return;
        }
        if !self.flows.pages.entries.contains_key(path)
            && !self.flows.runs.iter().any(|r| r.dir == path)
        {
            self.flows.read_at = None;
            self.flows
                .pages
                .entries
                .entry(path.to_owned())
                .or_default()
                .seen = Some(Instant::now());
        }
        self.poll_flow_runs(ui.ctx());
        let mut page = self.flows.pages.entries.remove(path).unwrap_or_default();
        let mut act = None;
        let runs = std::mem::take(&mut self.flows.runs);
        let project = self.selected.as_deref();
        let current = runs
            .iter()
            .find(|r| r.dir == path && Some(r.state.project.as_str()) == project);
        if let Some(run) = current {
            page.data.poll(ui.ctx(), run);
            act = ui
                .push_id(path, |ui| self.run_layout(ui, run, &mut page))
                .inner;
        } else {
            self.missing_run(ui, path);
        }
        self.flows.runs = runs;
        page.seen = Some(Instant::now());
        self.flows.pages.entries.insert(path.to_owned(), page);
        self.flows.pages.entries.retain(|_, p| {
            p.seen
                .is_some_and(|at| at.elapsed() < Duration::from_mins(5))
        });
        if let Some(action) = act {
            self.apply_flow_act(action);
        }
    }

    fn missing_run(&mut self, ui: &mut egui::Ui, path: &Path) {
        let name = control::run_name(path);
        if self.flows.starting.values().any(|p| p.run == name) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Starting the run…");
            });
        } else if let Some(error) = self.flows.pages.failed.get(&name) {
            ui.heading("Could not start the run");
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Choose flow…").clicked() {
                self.open_flow_picker();
            }
        } else if self.flows.reading.is_some() {
            ui.weak("Reading run…");
        } else {
            ui.weak("This run is unavailable. Its folder may have been removed.");
        }
    }

    fn run_layout(&mut self, ui: &mut egui::Ui, run: &Run, page: &mut Page) -> Option<Act> {
        let mut action = None;
        let act = &mut action;
        egui::Frame::new().inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .id_salt("run-page")
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.run_header_card(ui, run, act);
                    ui.add_space(12.0);
                    if !run.state.objectives.is_empty() {
                        super::objectives_ui::objectives_card(ui, run, &self.theme, act);
                        ui.add_space(12.0);
                    }
                    if page
                        .selected
                        .as_ref()
                        .is_some_and(|s| !run.state.steps.contains_key(s))
                    {
                        page.selected = None;
                    }
                    let width = ui.available_width();
                    if width >= 620.0 {
                        ui.horizontal_top(|ui| {
                            let left = (width * 0.34).clamp(222.0, 330.0);
                            ui.vertical(|ui| {
                                ui.set_width(left);
                                self.step_list(ui, run, page);
                            });
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.set_width((width - left - 32.0).max(200.0));
                                self.step_detail(ui, (run, page), act);
                            });
                        });
                    } else {
                        self.step_list(ui, run, page);
                        ui.separator();
                        self.step_detail(ui, (run, page), act);
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    if run.ended() {
                        self.run_summary_ui(ui, (run, page), act);
                    }
                    page.data.activity_and_history(ui, run, act);
                    if !run.ended() {
                        ui.weak("Closing the tab leaves this run active.");
                    }
                });
        });
        action
    }

    fn run_header_card(&self, ui: &mut egui::Ui, run: &Run, act: &mut Option<Act>) {
        egui::Frame::new()
            .fill(appearance::color(&self.theme.surface))
            .stroke(egui::Stroke::new(
                1.0,
                appearance::color(&self.theme.border),
            ))
            .corner_radius(appearance::RADIUS_MEDIUM)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.run_heading(ui, run, act);
                ui.add_space(8.0);
                status::progress_bar(ui, run, &self.theme, 0.0);
                if let Some(next) = next_action_line(run) {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(next)
                            .size(appearance::FONT_SMALL)
                            .weak(),
                    );
                }
            });
    }

    fn run_heading(&self, ui: &mut egui::Ui, run: &Run, act: &mut Option<Act>) {
        let (word, tone) = status::run_chip(run);
        let label = if word == "waits" {
            "Needs you"
        } else if run.state.held() && !run.ended() {
            "Waiting for retry"
        } else {
            word
        };
        ui.horizontal_wrapped(|ui| {
            ui.heading(&run.state.flow);
            status::chip(ui, label, tone.color(&self.theme));
            if run.ended() {
                if ui.button("Export report").clicked() {
                    *act = Some(Act::ExportReport(run.dir.clone()));
                }
            } else {
                let limit = run.state.max_parallel.clamp(1, control::MAX_PARALLEL);
                let minus = ui
                    .add_enabled(limit > 1, egui::Button::new("−").small())
                    .on_hover_text("Decrease max parallel agents")
                    .on_disabled_hover_text("Minimum parallelism is 1");
                if minus.clicked() {
                    *act = Some(Act::Limit(run.dir.clone(), limit.saturating_sub(1)));
                }
                ui.weak(format!("Max {limit}"));
                let plus = ui
                    .add_enabled(
                        limit < control::MAX_PARALLEL,
                        egui::Button::new("+").small(),
                    )
                    .on_hover_text("Increase max parallel agents")
                    .on_disabled_hover_text(format!(
                        "Maximum parallelism is {}",
                        control::MAX_PARALLEL
                    ));
                if plus.clicked() {
                    *act = Some(Act::Limit(run.dir.clone(), limit.saturating_add(1)));
                }
                if appearance::secondary_button(ui, "Cancel run…").clicked() {
                    *act = Some(Act::AskCancel(run.dir.clone()));
                }
            }
        });
        let count = run
            .state
            .steps
            .values()
            .filter(|s| s.status.passed())
            .count();
        let elapsed = run_duration(run, terminator_core::now());
        ui.weak(format!(
            "{}   ·   {count} of {} steps complete{elapsed}",
            control::run_name(&run.dir),
            run.state.steps.len()
        ));
        if !run.state.inputs.is_empty() {
            let values = super::inputs_form::inputs_line(&run.state.inputs);
            ui.add(egui::Label::new(&values).truncate())
                .on_hover_text(values);
        }
    }

    fn step_list(&self, ui: &mut egui::Ui, run: &Run, page: &mut Page) {
        let auto = current_step(run);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Steps");
            if page.selected.is_some() && ui.link("Follow progress").clicked() {
                page.selected = None;
            }
        });
        let height = if ui.available_width() < 400.0 && ui.ctx().content_rect().width() < 780.0 {
            172.0
        } else {
            420.0
        };
        egui::ScrollArea::vertical()
            .max_height(height)
            .id_salt("steps")
            .show(ui, |ui| {
                for id in &run.state.order {
                    let Some(step) = run.state.steps.get(id) else {
                        continue;
                    };
                    let selected = page.selected.as_deref().or(auto) == Some(id.as_str());
                    let style = status::step_style(step);
                    let color = style.color(&self.theme);
                    let response = appearance::status_row(appearance::StatusRowInput {
                        row: appearance::RowInput {
                            ui,
                            label: id,
                            icon: style.icon,
                            selected,
                            height: 30.0,
                            trailing: &duration(step, terminator_core::now()),
                            tint: appearance::color(&self.theme.text),
                        },
                        icon_tint: color,
                        spin: style.spin,
                    });
                    if response.clicked() {
                        page.selected = Some(id.clone());
                    }
                    let line = format!("{} · {}", mode(step), style.chip);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&line)
                                .size(appearance::FONT_CAPTION)
                                .color(color),
                        )
                        .truncate(),
                    )
                    .on_hover_text(line);
                    ui.add_space(5.0);
                }
            });
    }
}

fn next_action_line(run: &Run) -> Option<String> {
    if run.gone {
        return Some("Runner stopped unexpectedly.".into());
    }
    if run.ended() {
        return None;
    }
    let waiting = run.state.order.iter().find_map(|id| {
        let step = run.state.steps.get(id)?;
        status::waits_for_user(step).then(|| {
            let prompt = step
                .question
                .as_deref()
                .or(step.gate.as_deref())
                .unwrap_or("needs your input");
            format!("Waiting on: {id} ({prompt})")
        })
    });
    if waiting.is_some() {
        return waiting;
    }
    if run.state.held() {
        return Some("Waiting on: retry a failed step or cancel the run".into());
    }
    let running: Vec<&str> = run
        .state
        .order
        .iter()
        .filter(|id| {
            run.state
                .steps
                .get(*id)
                .is_some_and(|step| step.status == StepStatus::Running)
        })
        .map(String::as_str)
        .collect();
    (!running.is_empty()).then(|| format!("Running: {}", running.join(", ")))
}

fn current_step(run: &Run) -> Option<&str> {
    let rows = run
        .state
        .order
        .iter()
        .filter_map(|id| Some((id.as_str(), run.state.steps.get(id)?)));
    rows.clone()
        .find(|(_, s)| status::waits_for_user(s))
        .or_else(|| rows.clone().find(|(_, s)| s.status == StepStatus::Failed))
        .or_else(|| rows.clone().find(|(_, s)| s.status == StepStatus::Running))
        .or_else(|| {
            rows.clone()
                .filter(|(_, s)| s.finished.is_some())
                .max_by_key(|(_, s)| s.finished)
        })
        .or_else(|| rows.into_iter().next())
        .map(|(id, _)| id)
}

fn mode(step: &StepRun) -> String {
    if let Some(remote) = &step.remote {
        return format!(
            "{} · {}",
            remote.target.provider.command(),
            remote.target.host
        );
    }
    if step.gate.is_some() {
        return "Approval".into();
    }
    if !step.racers.is_empty() {
        return format!("{} racers", step.racers.len());
    }
    if step.job.is_some() {
        return "Claude Code · Background".into();
    }
    let agent = step
        .agent_kind
        .as_deref()
        .map(terminator_core::agents::display_name);
    match (&step.session, agent) {
        (Some(_), Some(name)) => format!("{name} · Terminal"),
        (Some(_), None) => "Terminal".into(),
        (None, Some(name)) => name.into(),
        _ => "Command".into(),
    }
}

fn elapsed(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn duration(step: &StepRun, now: u64) -> String {
    let end = step
        .finished
        .or_else(|| (step.status == StepStatus::Running).then_some(now));
    step.started
        .zip(end)
        .map_or_else(String::new, |(start, end)| {
            elapsed(end.saturating_sub(start))
        })
}

fn run_duration(run: &Run, now: u64) -> String {
    let steps = run.state.steps.values();
    let start = steps.clone().filter_map(|s| s.started).min();
    let end = if run.ended() {
        steps.filter_map(|s| s.finished).max()
    } else {
        Some(now)
    };
    start.zip(end).map_or_else(String::new, |(a, b)| {
        format!("   ·   {}", elapsed(b.saturating_sub(a)))
    })
}
