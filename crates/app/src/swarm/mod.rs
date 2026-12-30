//! Agent Swarm GUI: workspace tab (`DocumentKind::Swarm`, layout v18) for
//! starting, monitoring, and coordinating local multi-agent swarms.
//!
//! All SQLite reads and writes happen off the GUI thread. The GUI never starts
//! an agent directly; Start Swarm launches `terminator-hook swarm start` as a
//! detached background process (same safety model as Flows).
mod activity;
mod board_view;
mod columns;
mod computers;
mod decisions;
mod inspector;
mod launch;
mod new_form;
#[cfg(test)]
#[cfg(feature = "test-support")]
mod screen_tests;
mod sidebar;
mod submit;
mod summary;
#[cfg(test)]
mod swarm_tests;
pub(crate) use sidebar::{Glance, Seen, SwarmWorktrees, group_swarm_worktrees};
use sidebar::{Glances, Reveal, board_title};
use submit::{ActionResult, DraftRestore, merge_refresh, read_board};

use crate::*;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use terminator_core::swarm::{
    BoardSnapshot, CHANNEL_WORK, CreateTask, DEFAULT_WORKERS, UnblockInput, db, events, sessions,
    tasks, transitions,
};

pub(crate) const SWARM_TAB_TITLE: &str = "Agent swarm";
pub(crate) const SWARM_TAB_ICON: &str = "AgentMultiple";
const POLL_EVERY: Duration = Duration::from_secs(1);

/// Draft fields for creating a new swarm board from the GUI.
#[derive(Clone, Debug)]
pub(crate) struct NewSwarmDraft {
    pub(crate) open: bool,
    pub(crate) name: String,
    pub(crate) goal: String,
    pub(crate) lead: String,
    pub(crate) worker: String,
    pub(crate) reviewer: String,
    pub(crate) workers: u32,
    pub(crate) lease_mins: u64,
    pub(crate) auto_worktree: bool,
    /// Remote workers per saved SSH host.
    pub(crate) remote: BTreeMap<String, usize>,
}

impl Default for NewSwarmDraft {
    fn default() -> Self {
        Self {
            open: false,
            name: String::new(),
            goal: String::new(),
            lead: "claude".to_owned(),
            worker: "claude".to_owned(),
            reviewer: String::new(),
            workers: DEFAULT_WORKERS,
            lease_mins: 5,
            auto_worktree: true,
            remote: BTreeMap::new(),
        }
    }
}

/// Quick-add task draft inside an open board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuickTaskDraft {
    pub(crate) open: bool,
    pub(crate) key: String,
    pub(crate) role: String,
    pub(crate) brief: String,
    pub(crate) needs: String,
}

/// GUI-only state for the Swarm Board tab.
#[derive(Default)]
pub(crate) struct SwarmState {
    pub(crate) boards: Vec<BoardSnapshot>,
    pub(crate) selected_board: Option<String>,
    pub(crate) selected_task: Option<String>,
    /// The task whose thread showed in the last frame.
    shown_task: Option<String>,
    pub(crate) new_form: NewSwarmDraft,
    pub(crate) quick_task: QuickTaskDraft,
    pub(crate) reply_drafts: HashMap<String, String>,
    /// The board whose removal waits for confirmation.
    pub(crate) confirm_remove: Option<String>,
    pub(crate) starting: Option<Receiver<Result<String, String>>>,
    actions: Vec<Receiver<ActionResult>>,
    refreshing: Option<Receiver<Vec<Refreshed>>>,
    last_poll: Option<Instant>,
    /// What the sidebar rows of the task worktrees show.
    glances: Glances,
    /// The board and task to select when their board is read.
    reveal: Option<Reveal>,
    dirty: bool,
}

/// One board from a background refresh.
enum Refreshed {
    /// Its events moved on: everything was re-read.
    Changed(Box<BoardSnapshot>),
    /// No new events since the last read: tasks and threads are as they
    /// were. Config and runner status are cheap and can change without an
    /// event, so they are always fresh.
    Same {
        config: Box<terminator_core::swarm::BoardConfig>,
        status: terminator_core::swarm::RunnerStatus,
    },
}

/// Explicit user actions triggered from the Swarm Board UI.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SwarmAct {
    Refresh,
    OpenNewForm,
    CloseNewForm,
    RemoteSetup,
    StartSwarm,
    SelectBoard(String),
    SelectTask(Option<String>),
    SetLimit(PathBuf, u32),
    Stop(PathBuf),
    Resume(String),
    AskRemove(String),
    KeepBoard,
    Remove(String),
    AddTask(PathBuf),
    PostComment(PathBuf, String),
    UnblockTask(PathBuf, String),
    Decide(PathBuf, String),
    ReopenTask(PathBuf, String),
    RetryFailed(PathBuf, Vec<String>),
    FocusSession(String),
    PeekSession(String),
    InstructTask(PathBuf, String, String),
    PauseTask(PathBuf, String),
    OpenWorktreeDiff(PathBuf),
    CopySkill,
}

impl App {
    /// Opens or focuses the Agent Swarm Board workspace tab for the selected project.
    pub(crate) fn open_swarm_board(&mut self) {
        let Some(project) = self.selected_project().cloned() else {
            self.info = Some("Select a local project to open its Agent Swarm board.".into());
            return;
        };
        if project.path.starts_with("/__terminator_remote__") {
            self.info = Some("Agent Swarm requires a local project.".into());
            return;
        }
        self.hide_center_overlay();
        self.swarm.dirty = true;
        let origin = self
            .active_session
            .as_ref()
            .map(|sid| Tab::Terminal(sid.clone()));
        let after = self.editor_target(&project.id, origin.as_ref(), None);
        let tab = Tab::Document {
            path: project.path,
            kind: crate::document_view::DocumentKind::Swarm,
        };
        let _ = self
            .update_tx
            .send(Update::OpenDocument(project.id, tab, after));
    }

    /// Polls background reads, runner launches, and user mutations off the GUI thread.
    pub(super) fn poll_swarm_boards(&mut self, ctx: &egui::Context) {
        self.poll_swarm_start();
        self.poll_swarm_actions(ctx);
        if let Some(rx) = &self.swarm.refreshing {
            match rx.try_recv() {
                Ok(boards) => {
                    self.swarm.boards =
                        merge_refresh(std::mem::take(&mut self.swarm.boards), boards);
                    self.swarm.refreshing = None;
                    self.swarm.last_poll = Some(Instant::now());
                    self.ensure_selected_board();
                }
                Err(TryRecvError::Disconnected) => self.swarm.refreshing = None,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
        }
        let due = self.swarm.dirty
            || self
                .swarm
                .last_poll
                .is_none_or(|t| t.elapsed() >= POLL_EVERY);
        if due && self.swarm.refreshing.is_none() {
            self.swarm.dirty = false;
            self.spawn_swarm_refresh();
            ctx.request_repaint_after(Duration::from_millis(120));
        } else {
            ctx.request_repaint_after(POLL_EVERY);
        }
    }

    fn poll_swarm_start(&mut self) {
        let Some(rx) = &self.swarm.starting else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(board_id)) => {
                self.swarm.starting = None;
                self.swarm.selected_board = Some(board_id.clone());
                self.swarm.new_form.open = false;
                self.swarm.dirty = true;
                self.info = Some(format!("Swarm {board_id} is running."));
            }
            Ok(Err(err)) => {
                self.swarm.starting = None;
                self.error.set(err);
            }
            Err(TryRecvError::Disconnected) => self.swarm.starting = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    fn poll_swarm_actions(&mut self, ctx: &egui::Context) {
        let poll = self.swarm.poll_actions();
        if poll.succeeded {
            self.swarm.dirty = true;
        }
        if let Some(msg) = poll.infos.into_iter().last() {
            self.info = Some(msg);
        }
        if let Some(err) = poll.errors.into_iter().last() {
            self.error.set(err);
        }
        if self.swarm.has_pending_actions() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn ensure_selected_board(&mut self) {
        self.swarm.apply_reveal();
        let current_valid = self
            .swarm
            .selected_board
            .as_deref()
            .is_some_and(|id| self.swarm.boards.iter().any(|board| board.config.id == id));
        if !current_valid {
            self.swarm.selected_board = self
                .swarm
                .boards
                .first()
                .map(|board| board.config.id.clone());
            self.swarm.selected_task = None;
        }
    }

    fn spawn_swarm_refresh(&mut self) {
        let data = self.paths.data.clone();
        let project = self.selected.clone();
        let known: HashMap<String, i64> = self
            .swarm
            .boards
            .iter()
            .map(|b| (b.config.id.clone(), b.cursor))
            .collect();
        let (tx, rx) = channel();
        self.swarm.refreshing = Some(rx);
        std::thread::spawn(move || {
            let summaries = db::list_boards(&data, project.as_deref());
            let boards = summaries
                .iter()
                .filter_map(|item| {
                    let dir = db::board_dir(&data, &item.id).ok()?;
                    read_board(&dir, known.get(&item.id).copied())
                })
                .collect();
            let _ = tx.send(boards);
        });
    }

    fn run_swarm_job(
        &mut self,
        job: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
    ) {
        self.run_swarm_job_with_restore(None, job);
    }

    fn run_swarm_job_with_restore(
        &mut self,
        restore: Option<DraftRestore>,
        job: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
    ) {
        let (tx, rx) = channel();
        self.swarm.push_action(rx);
        std::thread::spawn(move || {
            let outcome = job();
            let _ = tx.send(ActionResult { outcome, restore });
        });
    }

    pub(super) fn apply_swarm_act(&mut self, ctx: &egui::Context, act: SwarmAct) {
        match act {
            SwarmAct::Refresh => self.swarm.dirty = true,
            SwarmAct::OpenNewForm => self.swarm.new_form.open = true,
            SwarmAct::CloseNewForm => self.swarm.new_form.open = false,
            SwarmAct::RemoteSetup => self.open_agent_setup(),
            SwarmAct::StartSwarm => self.start_new_swarm(),
            SwarmAct::SelectBoard(id) => {
                self.swarm.reveal = None;
                self.swarm.selected_board = Some(id);
                self.swarm.selected_task = None;
            }
            SwarmAct::SelectTask(key) => self.swarm.selected_task = key,
            SwarmAct::SetLimit(dir, count) => {
                self.run_swarm_job(move || {
                    events::set_pool_limit(&dir, count).map_err(|e| e.to_string())?;
                    Ok(Some(format!("Worker limit set to {count}.")))
                });
            }
            SwarmAct::Stop(dir) => {
                let paths = self.paths.clone();
                self.run_swarm_job(move || {
                    sessions::stop_board(&paths, &dir).map_err(|e| e.to_string())?;
                    Ok(Some("Stopping swarm runner…".to_owned()))
                });
            }
            SwarmAct::Resume(id) => self.resume_swarm(id),
            SwarmAct::AskRemove(id) => self.swarm.confirm_remove = Some(id),
            SwarmAct::KeepBoard => self.swarm.confirm_remove = None,
            SwarmAct::Remove(id) => {
                self.swarm.confirm_remove = None;
                let paths = self.paths.clone();
                self.run_swarm_job(move || {
                    sessions::remove_board(&paths, &id).map_err(|e| e.to_string())?;
                    Ok(Some(format!("Removed swarm {id}.")))
                });
            }
            SwarmAct::AddTask(dir) => self.submit_quick_task(dir),
            SwarmAct::PostComment(dir, key) => self.submit_comment(dir, key, false),
            SwarmAct::UnblockTask(dir, key) => self.submit_comment(dir, key, true),
            SwarmAct::Decide(dir, key) => self.submit_decision(dir, key),
            SwarmAct::ReopenTask(dir, key) => self.reopen_tasks(dir, vec![key]),
            SwarmAct::RetryFailed(dir, keys) => self.reopen_tasks(dir, keys),
            SwarmAct::FocusSession(sid) => self.go_session(&sid),
            SwarmAct::PeekSession(sid) => self.open_session_peek(&sid),
            SwarmAct::InstructTask(dir, key, session) => self.submit_instruct(dir, key, session),
            SwarmAct::PauseTask(dir, key) => self.pause_task(dir, key),
            SwarmAct::OpenWorktreeDiff(cwd) => {
                self.open_git_tab(Tab::ChangesDiff { cwd, staged: false });
            }
            SwarmAct::CopySkill => {
                ctx.copy_text("terminator-hook swarm skill".to_owned());
                self.info = Some("Copied `terminator-hook swarm skill` to clipboard.".into());
            }
        }
    }

    fn start_new_swarm(&mut self) {
        let Some(project) = self.selected_project().cloned() else {
            self.error.set("Select a local project first.");
            return;
        };
        if self.lsp.trust_answer(&project.path) == Some(false) {
            self.error
                .set("This project is not trusted; swarms stay off.");
            return;
        }
        let draft = self.swarm.new_form.clone();
        if draft.goal.trim().is_empty() {
            self.error.set("Enter a goal for the swarm.");
            return;
        }
        if draft.worker.trim().is_empty() {
            self.error
                .set("Enter a worker agent command (for example claude or codex).");
            return;
        }
        let hosts = self.worker_hosts(&draft.worker, &draft.remote);
        let remote = match computers::picked(hosts.as_deref().unwrap_or_default(), &draft.remote) {
            Ok(remote) => remote,
            Err(problem) => {
                self.error.set(problem);
                return;
            }
        };
        let Ok(exe) = std::env::current_exe() else {
            self.error.set("Could not find the terminator-hook helper.");
            return;
        };
        let program = terminator_core::sibling_exe(&exe, "terminator-hook");
        let board_id = format!("swarm-{}", terminator_core::now());
        let args = launch::runner_args(&launch::LaunchSpec {
            data: &self.paths.data,
            runtime: &self.paths.runtime,
            project_id: &project.id,
            board_id: &board_id,
            name: &draft.name,
            goal: &draft.goal,
            lead: &draft.lead,
            worker: &draft.worker,
            reviewer: &draft.reviewer,
            workers: draft.workers.clamp(1, 16),
            lease_secs: draft.lease_mins.clamp(1, 240).saturating_mul(60),
            auto_worktree: draft.auto_worktree,
            remote: &remote,
        });
        let launch_cfg = launch::SwarmLaunch {
            program,
            args,
            root: project.path,
            board_id: board_id.clone(),
        };
        self.spawn_swarm_runner(launch_cfg, launch::Ready::BoardCreated);
    }

    fn resume_swarm(&mut self, board_id: String) {
        // One runner start at a time: a second click waits for the first.
        if self.swarm.starting.is_some() {
            return;
        }
        let Some(root) = self
            .swarm
            .boards
            .iter()
            .find(|b| b.config.id == board_id)
            .map(|b| b.config.project_path.clone())
        else {
            return;
        };
        let Ok(exe) = std::env::current_exe() else {
            self.error.set("Could not find the terminator-hook helper.");
            return;
        };
        let launch_cfg = launch::SwarmLaunch {
            program: terminator_core::sibling_exe(&exe, "terminator-hook"),
            args: launch::resume_args(&self.paths.data, &self.paths.runtime, &board_id),
            root,
            board_id,
        };
        self.spawn_swarm_runner(launch_cfg, launch::Ready::RunnerLocked);
    }

    /// Starts a detached runner; `poll_swarm_start` reports the result.
    fn spawn_swarm_runner(&mut self, launch_cfg: launch::SwarmLaunch, ready: launch::Ready) {
        let data = self.paths.data.clone();
        let (tx, rx) = channel();
        self.swarm.starting = Some(rx);
        std::thread::spawn(move || {
            let board_id = launch_cfg.board_id.clone();
            let res = launch::start(&launch_cfg, &data, ready).map(|mut child| {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                board_id
            });
            let _ = tx.send(res);
        });
    }
}
