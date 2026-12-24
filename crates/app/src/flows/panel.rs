//! The Flows tool window: the hub of the selected project's flows. "Needs
//! you" holds every gate and question that waits, "Runs" the runs with one
//! row per step (`runs_view`), and "Flows" the flow files with Edit and Run
//! (`picker`). It reads the run state files and the flow files on worker
//! threads while it shows. Its buttons write the user's answers through
//! `terminator_core::flow::control` on a worker thread, and Remove and
//! Clear ended runs delete ended run folders there; they never start a
//! step, never type into a terminal and never close a session. Run starts
//! a flow only on its explicit click, after the trust answer.
use super::Run;
use crate::*;
use std::path::PathBuf;
use std::sync::mpsc::{TryRecvError, channel};
use terminator_core::flow::control::{self, RunError};

const READ_EVERY: Duration = Duration::from_secs(1);
/// How often the tool window reads the flow files again.
const READ_FLOWS_EVERY: Duration = Duration::from_secs(3);
/// Most ended runs shown for one project, newest first. Runs that did
/// not end always show.
const SHOWN_RUNS: usize = 10;
/// Most run folders read each second, newest first, of all projects. Older
/// runs that did not end are read too.
const READ_RUNS: usize = 100;
pub(super) const ROW_HEIGHT: f32 = 26.0;

/// One click in the panel.
pub(super) enum Act {
    RunFlow,
    ViewRun(String, PathBuf),
    /// Open the window with New flow.
    NewFlow,
    /// Open this flow file of the tool window's project in the editor.
    Edit(String),
    /// Run this flow file of the tool window's project (explicit click).
    Run(String),
    /// The trust answer for the tool window's project.
    Trust(bool),
    Go(String),
    /// Read-only screen peek of a step's session (`screen-v1`).
    Peek(String),
    /// Open working changes diff of a racer worktree.
    OpenDiff(PathBuf),
    ReviewChanges(PathBuf, bool),
    /// Open the answer text of a step that ran as a background process.
    OpenResult(PathBuf),
    Gate(PathBuf, String, super::gates::GateChoice),
    Answer(PathBuf, String),
    /// Store a mailbox message for a running step (`flow send`).
    SendMail(PathBuf, String),
    /// Start this failed step of this run again (explicit click).
    Retry(PathBuf, String),
    AskCancel(PathBuf),
    KeepRun,
    Cancel(PathBuf),
    /// Show (true) or hide the steps of a run.
    Toggle(PathBuf, bool),
    /// Delete the folder of one ended run.
    Remove(PathBuf),
    /// Export Markdown summary of an ended run (`report.md`).
    ExportReport(PathBuf),
    /// Load read-only CI/PR/TODO checks for a flow worktree.
    LoadChecks(PathBuf),
    AskClear,
    KeepRuns,
    /// Delete the folders of these ended runs.
    Clear,
    /// Set the most agents of this run at one time (`flow limit`).
    Limit(PathBuf, u32),
    /// Verify one objective off the GUI thread (`manual_pass` for manual objectives).
    VerifyObjective(PathBuf, usize, Option<bool>),
}

/// "running", "done", "stopped" or "stopped (runner gone)".
pub(super) fn run_status(run: &Run) -> &'static str {
    run.status().label()
}

/// The runs of `project` that the tool window shows: the newest runs, and
/// every run that did not end (a gate or a question there waits for the
/// user, however old the run is).
pub(super) fn shown_runs<'a>(runs: &'a [Run], project: Option<&str>) -> Vec<&'a Run> {
    runs.iter()
        .filter(|run| project == Some(run.state.project.as_str()))
        .enumerate()
        .filter(|(index, run)| *index < SHOWN_RUNS || !run.ended())
        .map(|(_, run)| run)
        .collect()
}

/// Delete each run folder; keeps going after a refusal and gives the first.
fn remove_all(data: &std::path::Path, dirs: &[PathBuf]) -> Result<(), RunError> {
    let mut first = Ok(());
    for dir in dirs {
        if let Err(error) = control::remove(data, dir)
            && first.is_ok()
        {
            first = Err(error);
        }
    }
    first
}

impl App {
    fn poll_report_export(&mut self) {
        let Some(rx) = &self.flows.report_export else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(path)) => {
                self.flows.report_export = None;
                self.info = Some(format!(
                    "Exported run report to {}.",
                    services::compact_path(&path)
                ));
                self.open_file(crate::app::OpenFileInput {
                    path,
                    line: None,
                    split: None,
                    external: false,
                });
            }
            Ok(Err(err)) => {
                self.flows.report_export = None;
                self.error.set(format!("Flow report: {err}"));
            }
            Err(TryRecvError::Disconnected) => self.flows.report_export = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Takes finished reads and answers, and starts the next read.
    pub(super) fn poll_flow_runs(&mut self, ctx: &egui::Context) {
        self.poll_flow_result(ctx);
        self.flows.checks.poll();
        self.poll_report_export();
        if let Some((read_id, receiver)) = &self.flows.reading
            && let Ok(runs) = receiver.try_recv()
        {
            if *read_id == self.flows.read_gen {
                self.flows.runs = runs;
            }
            self.flows.reading = None;
        }
        self.flows
            .starting
            .retain(|_, pending| match pending.waiting(&self.flows.runs) {
                Ok(waiting) => waiting,
                Err(error) => {
                    self.flows
                        .pages
                        .failed
                        .insert(pending.run.clone(), error.clone());
                    self.error.set(format!("Flow: {error}"));
                    false
                }
            });
        let mut failed = None;
        let mut restore = Vec::new();
        self.flows
            .acting
            .retain(|receiver| match receiver.try_recv() {
                Ok(Ok(())) | Err(TryRecvError::Disconnected) => false,
                Ok(Err((error, draft))) => {
                    failed = Some(error);
                    if let Some(entry) = draft {
                        restore.push(entry);
                    }
                    false
                }
                Err(TryRecvError::Empty) => true,
            });
        for (kind, key, text) in restore {
            match kind {
                super::DraftKind::Question => {
                    self.flows.drafts.entry(key).or_insert(text);
                }
                super::DraftKind::Mail => {
                    self.flows.mail_drafts.entry(key).or_insert(text);
                }
            }
        }
        if let Some(error) = failed {
            self.error.set(format!("Flow: {error}"));
        }
        let due = self
            .flows
            .read_at
            .is_none_or(|at| at.elapsed() >= READ_EVERY);
        if self.flows.reading.is_none() && due {
            self.start_flow_read();
        }
        ctx.request_repaint_after(READ_EVERY);
    }

    /// Reads the run folders, and the newest events of the live runs, on a
    /// worker thread.
    fn start_flow_read(&mut self) {
        let data = self.paths.data.clone();
        let ended = std::sync::Arc::clone(&self.flows.ended_runs);
        let read_id = self.flows.read_gen;
        // A restored or historical run tab may predate the recent list.
        let older = self.flows.pages.open_dirs(&data);
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new()
            .name("flow-runs".into())
            .spawn(move || {
                let mut ended = ended.lock().unwrap_or_else(|poison| poison.into_inner());
                let mut runs: Vec<Run> = control::recent_runs(&data, READ_RUNS, &mut ended)
                    .into_iter()
                    .map(|(dir, state)| Run::read(dir, state))
                    .collect();
                for dir in older {
                    if !runs.iter().any(|r| r.dir == dir)
                        && let Ok(state) = control::read_state(&dir)
                    {
                        runs.push(Run::read(dir, state));
                    }
                }
                let _ = sender.send(runs);
            });
        if spawned.is_ok() {
            self.flows.reading = Some((read_id, receiver));
        }
        self.flows.read_at = Some(Instant::now());
    }

    /// Takes the finished read of the flow files and starts the next one:
    /// at once for another project, else every few seconds.
    fn poll_tool_flows(&mut self) {
        if let Some(receiver) = &self.flows.tool_loading
            && let Ok(loaded) = receiver.try_recv()
        {
            self.flows.tool_flows = Some(loaded);
            self.flows.tool_loading = None;
        }
        let Some(project) = self.selected_project() else {
            return;
        };
        let other = self
            .flows
            .tool_flows
            .as_ref()
            .is_none_or(|loaded| loaded.project != project.id);
        let due = self
            .flows
            .tool_read_at
            .is_none_or(|at| at.elapsed() >= READ_FLOWS_EVERY);
        if self.flows.tool_loading.is_some() || !(other || due) {
            return;
        }
        let (id, root) = (project.id.clone(), project.path.clone());
        let plugin_files = self.plugin_flow_files();
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new()
            .name("flow-files".into())
            .spawn(move || {
                let mut loaded = super::load_flows(id, root);
                loaded.files.extend(plugin_files);
                let _ = sender.send(loaded);
            });
        if spawned.is_ok() {
            self.flows.tool_loading = Some(receiver);
        }
        self.flows.tool_read_at = Some(Instant::now());
    }

    /// Writes one answer off the GUI thread and reads the runs again soon.
    pub(super) fn flow_act(
        &mut self,
        work: impl FnOnce() -> Result<(), RunError> + Send + 'static,
    ) {
        self.flow_act_with_draft(None, work);
    }

    fn flow_act_with_draft(
        &mut self,
        draft: Option<(super::DraftKind, (PathBuf, String), String)>,
        work: impl FnOnce() -> Result<(), RunError> + Send + 'static,
    ) {
        self.flows.read_gen = self.flows.read_gen.wrapping_add(1);
        self.flows.reading = None;
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new()
            .name("flow-answer".into())
            .spawn(move || {
                let _ = sender.send(work().map_err(|error| (error.to_string(), draft)));
            });
        if spawned.is_ok() {
            self.flows.acting.push(receiver);
            self.flows.read_at = None;
        } else {
            self.error.set("Flow: could not write the answer");
        }
    }

    /// The flow files of the selected project, once read.
    pub(super) fn tool_flows(&self) -> Option<&super::LoadedFlows> {
        self.flows
            .tool_flows
            .as_ref()
            .filter(|loaded| self.selected.as_deref() == Some(loaded.project.as_str()))
    }

    pub(crate) fn flows_panel(&mut self, ui: &mut egui::Ui) {
        self.poll_flow_runs(ui.ctx());
        self.poll_tool_flows();
        let mut act = None;
        flows_header(
            ui,
            self.selected.is_some() && self.flows.confirm_clear.is_none(),
            &mut act,
        );
        self.confirm_clear_runs(ui.ctx(), &mut act);
        ui.add_space(4.0);
        let runs = std::mem::take(&mut self.flows.runs);
        let shown = shown_runs(&runs, self.selected.as_deref());
        let no_flows = self
            .tool_flows()
            .is_some_and(|loaded| loaded.files.is_empty());
        if self.selected_project().is_none() {
            ui.weak("Select a local project to see its flows.");
        } else if shown.is_empty() && no_flows {
            empty_state(ui, &mut act);
        } else {
            appearance::sidebar_scroll("flows-tool").show(ui, |ui| {
                self.needs_you_section(ui, &shown, &mut act);
                self.runs_section(ui, &shown, &mut act);
                self.flow_files_section(ui, &runs, &mut act);
            });
        }
        // Taken only to draw without a clone; nothing changes them meanwhile.
        self.flows.runs = runs;
        if let Some(act) = act {
            self.apply_flow_act(act);
        }
    }

    /// A run can be cancelled even when the sidebar is hidden.
    pub(super) fn flow_cancel_dialog(&mut self, ctx: &egui::Context) {
        let mut act = None;
        if let Some(dir) = self.flows.confirm_cancel.clone() {
            let window = self.popups.window(ctx, "Cancel flow run?");
            let dialog = appearance::Confirm::new(
                "Cancel this run?",
                "Local background jobs stop. Terminals stay open. Remote agents can continue. No new step starts.",
            )
            .cancel(appearance::ConfirmButton::new("Keep"))
            .destructive(appearance::ConfirmButton::new("Cancel run"));
            match appearance::confirm(ctx, window, dialog, |_| {}) {
                Some(appearance::ConfirmAnswer::Destructive) => act = Some(Act::Cancel(dir)),
                Some(_) => act = Some(Act::KeepRun),
                None => {}
            }
        }
        if let Some(act) = act {
            self.apply_flow_act(act);
        }
    }

    pub(super) fn apply_flow_act(&mut self, act: Act) {
        match act {
            Act::ViewRun(project, dir) => self.open_flow_run_tab(&project, dir),
            Act::RunFlow | Act::NewFlow => self.open_flow_picker(),
            Act::Edit(file) => {
                if let Some(loaded) = self.tool_flows().cloned() {
                    self.open_flow_tab(&loaded.project, &loaded.root, &file);
                }
            }
            Act::Run(file) => {
                if let Some(loaded) = self.tool_flows().cloned() {
                    let inputs = loaded
                        .files
                        .iter()
                        .find(|flow| flow.file == file)
                        .map(|flow| flow.inputs.clone())
                        .unwrap_or_default();
                    self.request_flow_run(&loaded, &file, &inputs);
                }
            }
            Act::Trust(trusted) => {
                if let Some(root) = self.tool_flows().map(|loaded| loaded.root.clone()) {
                    self.answer_task_trust(&root, trusted);
                }
            }
            Act::Go(session) => self.go_session(&session),
            Act::Peek(session) => self.open_session_peek(&session),
            Act::ReviewChanges(cwd, staged) => self.open_git_tab(Tab::ChangesDiff { cwd, staged }),
            Act::OpenDiff(path) => self.open_git_tab(Tab::ChangesDiff {
                cwd: path,
                staged: false,
            }),
            Act::OpenResult(path) => self.check_flow_result(path),
            Act::Gate(dir, step, choice) => {
                self.flow_act(move || control::answer_gate(&dir, &step, choice.answer()));
            }
            Act::Answer(dir, step) => {
                let key = (dir.clone(), step.clone());
                let text = self.flows.drafts.remove(&key).unwrap_or_default();
                let restore = text.clone();
                self.flow_act_with_draft(
                    Some((super::DraftKind::Question, key, restore)),
                    move || control::answer_question(&dir, &step, &text),
                );
            }
            Act::SendMail(dir, step) => {
                let key = (dir.clone(), step.clone());
                let text = self.flows.mail_drafts.remove(&key).unwrap_or_default();
                let restore = text.clone();
                self.flow_act_with_draft(Some((super::DraftKind::Mail, key, restore)), move || {
                    control::send_message(&dir, &step, &text).map(|_| ())
                });
            }
            Act::Retry(dir, step) => {
                self.flow_act(move || control::retry(&dir, &step));
            }
            Act::AskCancel(dir) => self.flows.confirm_cancel = Some(dir),
            Act::KeepRun => self.flows.confirm_cancel = None,
            Act::Cancel(dir) => {
                self.flows.confirm_cancel = None;
                self.flow_act(move || control::cancel(&dir));
            }
            Act::Toggle(dir, open) => {
                self.flows.expanded.insert(dir, open);
            }
            Act::Remove(dir) => self.remove_flow_runs(vec![dir]),
            Act::ExportReport(dir) => self.export_flow_run_report(dir),
            Act::LoadChecks(wt) => self.request_flow_checks(wt),
            Act::AskClear => self.prepare_clear_runs(),
            Act::KeepRuns => self.flows.confirm_clear = None,
            Act::Clear => self.delete_confirmed_runs(),
            Act::Limit(dir, count) => {
                self.flow_act(move || control::set_limit(&dir, count));
            }
            Act::VerifyObjective(dir, index, manual_pass) => {
                self.verify_flow_objective(dir, index, manual_pass);
            }
        }
    }

    fn verify_flow_objective(&mut self, dir: PathBuf, index: usize, manual_pass: Option<bool>) {
        let root = self
            .flows
            .runs
            .iter()
            .find(|run| run.dir == dir)
            .and_then(|run| {
                self.state
                    .projects
                    .iter()
                    .find(|project| project.id == run.state.project)
                    .map(|project| project.path.clone())
            })
            .or_else(|| self.selected_project().map(|project| project.path.clone()));
        let Some(root) = root else {
            self.error
                .set("Flow: project folder unavailable for objective verification");
            return;
        };
        self.flow_act(move || {
            terminator_core::flow::objectives::verify_objective(&dir, &root, index, manual_pass)
                .map(|_| ())
        });
    }

    /// Export an ended run's Markdown report off the GUI thread.
    fn export_flow_run_report(&mut self, dir: PathBuf) {
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("flow-report".into())
            .spawn(move || {
                let res = terminator_core::flow::report::write_run_report(&dir)
                    .map_err(|err| err.to_string());
                let _ = tx.send(res);
            })
            .is_ok()
        {
            self.flows.report_export = Some(rx);
        }
    }

    /// Delete ended run folders off the GUI thread and forget their GUI
    /// state. `control::remove` refuses a run that did not end.
    pub(super) fn remove_flow_runs(&mut self, dirs: Vec<PathBuf>) {
        for dir in &dirs {
            self.flows.expanded.remove(dir);
            self.flows.drafts.retain(|(run, _), _| run != dir);
            self.flows.mail_drafts.retain(|(run, _), _| run != dir);
            self.flows.mail_open.retain(|(run, _)| run != dir);
        }
        let data = self.paths.data.clone();
        self.flow_act(move || remove_all(&data, &dirs));
    }
}

pub(super) use super::review::{empty_state, flows_header, section_title};
