//! Flows: steps for agents, with an order and human gates
//! (`.terminator/flows/NAME.toml`, see `terminator_core::flow`).
//!
//! The GUI never runs a step itself. Run flow… starts `terminator-hook
//! flow run` as a detached background process with no terminal (`launch`),
//! only on an explicit Run and never for a project marked not trusted;
//! that runner does the work and continues when the GUI closes. The Flows tool window shows the
//! runs from their state files and writes the user's answers (approve,
//! reject, answer, cancel) with the same code as the CLI. New flow and
//! Edit open the native flow editor (`editor`). Files are read and written
//! on worker threads.
mod checks;
mod clear;
mod editor;
mod gates;
#[cfg(test)]
mod gates_tests;
pub(crate) use editor::{FLOW_ACTIONS, FLOW_TAB_ICON};
mod inputs_form;
mod launch;
mod objectives_ui;
mod panel;
mod picker;
mod prepare;
#[cfg(test)]
mod retry_tests;
mod review;
mod run_page;
mod runs_view;
mod status;
mod step_view;
pub(crate) use status::chip;
#[cfg(test)]
mod tests;

use crate::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use terminator_core::flow::{Input, RunState, control, files};

/// One flow file of a project: its name and step count, or why it is
/// refused.
#[derive(Clone, Debug)]
pub(crate) struct FlowFile {
    /// The file name without `.toml`.
    pub(crate) file: String,
    pub(crate) flow: Result<(String, usize), String>,
    /// The flow's run inputs (none for a refused file): Run asks for them.
    pub(crate) inputs: Vec<(String, Input)>,
    /// An enabled plugin's flow: plugin ID and flow name. It has no Edit.
    pub(crate) plugin: Option<(String, String)>,
}

/// The flow files of one project.
#[derive(Clone, Debug, Default)]
pub(crate) struct LoadedFlows {
    pub(crate) project: String,
    pub(crate) root: PathBuf,
    pub(crate) files: Vec<FlowFile>,
}

/// One run with its folder.
#[derive(Clone)]
pub(crate) struct Run {
    pub(crate) dir: PathBuf,
    pub(crate) state: RunState,
    /// The run did not end, but its runner is gone (its terminal closed,
    /// the process was killed, or the computer restarted): nothing
    /// changes it again. Its steps that did not end show as cancelled.
    pub(crate) gone: bool,
}

impl Run {
    /// A run as the worker thread reads it. Blocking (the runner's lock):
    /// call it off the GUI thread.
    pub(crate) fn read(dir: PathBuf, state: RunState) -> Self {
        // A gone run's open steps show as cancelled: Approve, answers and
        // Cancel go to no runner, so they do not show.
        let view = control::run_view(&dir, state);
        Self {
            gone: view.status == control::RunStatus::RunnerGone,
            dir,
            state: view.state,
        }
    }

    /// The run's status: running, done, stopped or runner gone.
    pub(crate) fn status(&self) -> control::RunStatus {
        control::RunStatus::of(&self.state, !self.gone)
    }

    /// Ended, or its runner is gone: Remove and Run again apply.
    pub(crate) fn ended(&self) -> bool {
        self.status().ended()
    }

    /// True for a run of the flow file `file` of `project`.
    pub(crate) fn of_flow(&self, project: &str, file: &str) -> bool {
        self.state.project == project && self.state.file == file
    }
}

/// Which draft map to restore if an async flow action fails.
pub(super) enum DraftKind {
    Question,
    Mail,
}

/// Error plus optional draft to restore if sending an answer or mailbox note fails.
type ActFailure = (String, Option<(DraftKind, (PathBuf, String), String)>);
type ActResult = Result<(), ActFailure>;

/// The Run flow window and the Flows tool window.
#[derive(Default)]
pub(crate) struct FlowsState {
    open: bool,
    loading: Option<Receiver<LoadedFlows>>,
    loaded: Option<LoadedFlows>,
    /// The typed name of a new flow.
    new_name: String,
    /// The flow editors by flow file path: one per editor tab, and each
    /// flow with changes that are not saved (also when its tab is closed).
    pub(crate) editors: HashMap<PathBuf, editor::Slot>,
    /// Where the current quit is with editors whose content is not saved.
    quit: editor::Quit,
    /// The editors that a pane painted this frame.
    visible: std::collections::HashSet<PathBuf>,
    pages: run_page::Pages,
    open_result: Option<(Option<String>, Receiver<Option<PathBuf>>)>,
    /// One pending runner per flow file until its run appears or startup fails.
    starting: HashMap<PathBuf, launch::Pending>,
    /// Ended runs whose banner the user closed, by run folder.
    banner_hidden: std::collections::HashSet<PathBuf>,
    /// The runs of the last read, newest first.
    runs: Vec<Run>,
    reading: Option<(u64, Receiver<Vec<Run>>)>,
    read_gen: u64,
    read_at: Option<Instant>,
    /// Older ended run folders that the reads skip (one read at a time).
    ended_runs: std::sync::Arc<std::sync::Mutex<control::EndedRuns>>,
    /// Answers that a worker thread writes now.
    acting: Vec<Receiver<ActResult>>,
    /// Typed answers to open questions, by run folder and step.
    drafts: HashMap<(PathBuf, String), String>,
    /// Typed mailbox messages (`flow send`), by run folder and step.
    mail_drafts: HashMap<(PathBuf, String), String>,
    /// Running steps whose inline mailbox composer is toggled open (GUI memory only).
    mail_open: std::collections::HashSet<(PathBuf, String)>,
    /// Hover-to-Peek dwell timers, kept separate per view so a non-hovered
    /// view never clears the hovered view's timer.
    peek_hover_sidebar: Option<step_view::PeekHover>,
    peek_hover_editor: Option<step_view::PeekHover>,
    /// The run whose Cancel waits for confirmation.
    confirm_cancel: Option<PathBuf>,
    /// Clear ended runs waits for confirmation.
    confirm_clear: Option<clear::Clear>,
    /// Runs whose steps the user showed (true) or hid, by run folder.
    expanded: HashMap<PathBuf, bool>,
    /// The flow files of the selected project for the Flows tool window,
    /// read on a worker thread while it shows.
    tool_flows: Option<LoadedFlows>,
    tool_loading: Option<Receiver<LoadedFlows>>,
    tool_read_at: Option<Instant>,
    /// Where the Run flow window moves next frame, so its list fits.
    picker_top: Option<egui::Pos2>,
    /// The Run inputs form of a flow with inputs, after a Run click.
    inputs_form: Option<inputs_form::InputsForm>,
    /// Exported Markdown run report written on a worker thread.
    report_export: Option<Receiver<Result<PathBuf, String>>>,
    /// Read-only CI/PR/TODO checks for flow worktrees (#347).
    checks: checks::ChecksState,
    /// Steps checked off in the guided review checklist of ended runs (GUI memory only).
    review_checked: std::collections::HashSet<(PathBuf, String)>,
    /// The runners that Run started: a test starts no process.
    #[cfg(test)]
    launched: Vec<launch::Launch>,
}

impl FlowsState {
    fn busy(&self, loaded: &LoadedFlows, file: &str, runs: &[Run]) -> bool {
        (!self.starting.is_empty()
            && files::path_of(&loaded.root, file)
                .is_ok_and(|path| self.starting.contains_key(&path)))
            || runs
                .iter()
                .any(|run| !run.ended() && run.of_flow(&loaded.project, file))
    }

    pub(crate) fn begin_frame(&mut self) {
        self.visible.clear();
    }

    /// A pane shows the editor of `path` this frame.
    pub(crate) fn mark_visible(&mut self, path: &std::path::Path) {
        self.visible.insert(path.into());
    }

    /// Tests: the Run inputs form shows.
    #[cfg(test)]
    pub(crate) fn inputs_form_open(&self) -> bool {
        self.inputs_form.is_some()
    }

    /// Tests: show `runs` and drop the read in flight, so that no read of
    /// the run folders replaces them in the next frames.
    #[cfg(test)]
    pub(crate) fn set_runs(&mut self, runs: Vec<Run>) {
        self.runs = runs;
        self.reading = None;
        self.read_at = Some(Instant::now());
    }
}

/// Read and check every flow file of a project. Blocking: call it on a
/// worker thread. A missing folder gives no files.
pub(crate) fn load_flows(project: String, root: PathBuf) -> LoadedFlows {
    let files = files::names(&root)
        .into_iter()
        .map(|file| {
            let loaded = files::load(&root, &file);
            let inputs = loaded
                .as_ref()
                .map(|flow| flow.inputs.clone().into_iter().collect())
                .unwrap_or_default();
            FlowFile {
                flow: loaded
                    .map(|flow| (flow.name, flow.steps.len()))
                    .map_err(|error| error.to_string()),
                inputs,
                file,
                plugin: None,
            }
        })
        .collect();
    LoadedFlows {
        project,
        root,
        files,
    }
}

impl App {
    /// Resolve an enabled plugin flow by its entry in `loaded`.
    pub(super) fn plugin_flow(
        &self,
        loaded: &LoadedFlows,
        file: &str,
    ) -> Option<terminator_core::flow::Flow> {
        let (plugin_id, flow_name) = loaded
            .files
            .iter()
            .find(|candidate| candidate.file == file)
            .and_then(|candidate| candidate.plugin.as_ref())?;
        self.enabled_plugins()
            .find(|(id, _)| *id == plugin_id)
            .and_then(|(_, plugin)| {
                plugin
                    .contents
                    .flows
                    .iter()
                    .find(|entry| entry.name == *flow_name)
            })
            .map(|entry| entry.flow.clone())
    }

    /// Open the Flows window for the selected local project and read its
    /// flow files in the background.
    pub(crate) fn open_flow_picker(&mut self) {
        let Some(project) = self.selected_project() else {
            self.info = Some("Select a local project, then run a flow.".into());
            return;
        };
        let (id, root) = (project.id.clone(), project.path.clone());
        let plugin_files = self.plugin_flow_files();
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new()
            .name("flow-files".into())
            .spawn(move || {
                let mut loaded = load_flows(id, root);
                loaded.files.extend(plugin_files);
                let _ = sender.send(loaded);
            });
        if spawned.is_err() {
            self.info = Some("Could not read the flow files.".into());
            return;
        }
        self.flows.loading = Some(receiver);
        self.flows.loaded = None;
        self.flows.open = true;
    }

    /// Shows the Flows tool window in the right sidebar. Projects there
    /// take precedence over the tool, so clear them.
    pub(crate) fn open_flows_tool(&mut self) {
        self.preferences.right_projects = false;
        self.preferences.tool = SidebarTool::Flows;
        self.preferences.visible = true;
    }

    /// The Flows rows of the workspace new-tab menu: the Flows window (run,
    /// new, edit) and the Flows tool window (the runs).
    pub(crate) fn flow_menu_items(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.weak("Flows");
        if appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: Action::RunFlow.label(),
            icon: Action::RunFlow.icon(),
            shortcut: &self.shortcut_label(Action::RunFlow),
        })
        .on_hover_text("Run, make or edit a flow of this project's .terminator/flows folder")
        .clicked()
        {
            self.open_flow_picker();
            ui.close();
        }
        if appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: "New flow…",
            icon: "Pencil",
            shortcut: "",
        })
        .on_hover_text("Name a new flow, then make it in the flow editor")
        .clicked()
        {
            self.open_flow_picker();
            ui.close();
        }
        if appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: "Show flows",
            icon: "PanelRight",
            shortcut: "",
        })
        .on_hover_text("Open the Flows tool window: runs, gates and questions")
        .clicked()
        {
            self.open_flows_tool();
            ui.close();
        }
        if appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: "Agent swarm",
            icon: "AgentMultiple",
            shortcut: "",
        })
        .on_hover_text("Open the Agent Swarm board tab: shared task queue, leases, and worker pool")
        .clicked()
        {
            self.open_swarm_board();
            ui.close();
        }
    }

    /// Run one flow on an explicit Run click: the runner starts as a
    /// background process with no terminal. For a project marked not
    /// trusted nothing starts.
    /// The Flows tool window then shows, so the run is in view. False when
    /// the run did not start.
    #[cfg(test)]
    pub(crate) fn run_flow(&mut self, loaded: &LoadedFlows, file: &str) -> bool {
        self.run_flow_with(loaded, file, &[])
    }

    /// [`App::run_flow`] with the run's input values (`--set`). A value
    /// with a control character is refused.
    pub(crate) fn run_flow_with(
        &mut self,
        loaded: &LoadedFlows,
        file: &str,
        values: &[(String, String)],
    ) -> bool {
        self.run_assigned_flow((loaded, file), values, None)
    }

    fn run_assigned_flow(
        &mut self,
        (loaded, file): (&LoadedFlows, &str),
        values: &[(String, String)],
        machines: Option<String>,
    ) -> bool {
        if values
            .iter()
            .any(|(_, value)| !terminator_core::flow::inputs::value_ok(value))
        {
            self.info = Some("An input value has a control character or is too long.".into());
            return false;
        }
        if self.flow_run_waits_for_save(loaded, file) {
            return false;
        }
        // The explicit Run is the consent. Only a saved "Don't trust" refuses.
        if self.lsp.trust_answer(&loaded.root) == Some(false) {
            self.info = Some("This project is not trusted; its flows stay off.".into());
            return false;
        }
        if !files::plain_name(file) || !self.project_available(&loaded.project) {
            self.info = Some("The flow's project is not open.".into());
            return false;
        }
        let Ok(path) = files::path_of(&loaded.root, file) else {
            return false;
        };
        if self.flows.busy(loaded, file, &self.flows.runs) {
            self.info = Some(format!("The flow {file} is already starting or running."));
            return false;
        }
        let Ok(program) = std::env::current_exe() else {
            self.info = Some("Could not find the terminator-hook helper.".into());
            return false;
        };
        if self.selected.as_deref() != Some(loaded.project.as_str()) {
            self.select_project(loaded.project.clone());
        }
        // Keep the name within 128 bytes, even for a long file name.
        let run = format!(
            "{file:.107}-{}-{:.8}",
            terminator_core::now(),
            terminator_core::id()
        );
        let folders = (self.paths.data.as_path(), self.paths.runtime.as_path());
        // A plugin flow: the runner reads it from the enabled plugin.
        let plugin = (loaded.files.iter())
            .find(|candidate| candidate.file == file)
            .and_then(|candidate| candidate.plugin.clone());
        let flow_name = plugin.as_ref().map_or(file, |(_, name)| name.as_str());
        let mut args = launch::runner_args(folders, (&loaded.project, flow_name, &run), values);
        if let Some((id, _)) = &plugin {
            args.insert(2, format!("--plugin={id}"));
        }
        if let Some(json) = machines {
            args.insert(2, format!("--machines={json}"));
        }
        let launch = launch::Launch {
            program: terminator_core::sibling_exe(&program, "terminator-hook"),
            args,
            root: loaded.root.clone(),
            run,
        };
        let dir = self
            .paths
            .data
            .join(terminator_core::flow::RUN_DIR)
            .join(&launch.run);
        if !self.start_flow_runner(path, launch) {
            return false;
        }
        self.open_flows_tool();
        self.open_flow_run_tab(&loaded.project, dir);
        true
    }

    /// Starts the runner on a worker thread. A runner that does not start
    /// shows its error.
    fn start_flow_runner(&mut self, path: PathBuf, launch: launch::Launch) -> bool {
        let (sender, receiver) = channel();
        let run = launch.run.clone();
        #[cfg(test)]
        {
            self.flows.launched.push(launch);
            let _ = sender.send(Ok(()));
        }
        #[cfg(not(test))]
        {
            let data = self.paths.data.clone();
            if std::thread::Builder::new()
                .name("flow-runner".into())
                .spawn(move || match launch::start(&launch, &data) {
                    Ok(mut child) => {
                        let _ = sender.send(Ok(()));
                        let _ = child.wait();
                    }
                    Err(error) => {
                        let _ = sender.send(Err(error));
                    }
                })
                .is_err()
            {
                self.error.set("Flow: could not start the runner");
                return false;
            }
        }
        self.flows
            .starting
            .insert(path, launch::Pending::new(run, receiver));
        self.flows.read_at = None;
        true
    }
}
