//! Agent Swarm GUI: workspace tab (`DocumentKind::Swarm`, layout v18) for
//! starting, monitoring, and coordinating local multi-agent swarms.
//!
//! All SQLite reads and writes happen off the GUI thread. The GUI never starts
//! an agent directly; Start Swarm launches `terminator-hook swarm start` as a
//! detached background process (same safety model as Flows).
mod board_view;
mod inspector;
mod launch;
mod new_form;

use crate::*;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use terminator_core::swarm::{
    BoardSnapshot, CHANNEL_WORK, CreateTask, DEFAULT_WORKERS, UnblockInput, db, events, tasks,
    transitions,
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
        }
    }
}

/// Quick-add task draft inside an open board.
#[derive(Clone, Debug, Default)]
pub(crate) struct QuickTaskDraft {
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
    pub(crate) new_form: NewSwarmDraft,
    pub(crate) quick_task: QuickTaskDraft,
    pub(crate) reply_draft: String,
    pub(crate) decision_drafts: HashMap<String, String>,
    pub(crate) starting: Option<Receiver<Result<String, String>>>,
    pub(crate) action: Option<Receiver<Result<Option<String>, String>>>,
    refreshing: Option<Receiver<Vec<BoardSnapshot>>>,
    last_poll: Option<Instant>,
    dirty: bool,
}

/// Explicit user actions triggered from the Swarm Board UI.
pub(super) enum SwarmAct {
    Refresh,
    OpenNewForm,
    CloseNewForm,
    StartSwarm,
    SelectBoard(String),
    SelectTask(Option<String>),
    SetLimit(PathBuf, u32),
    Stop(PathBuf),
    Remove(String),
    AddTask(PathBuf),
    PostComment(PathBuf, String),
    UnblockTask(PathBuf, String),
    Decide(PathBuf, String),
    ReopenTask(PathBuf, String),
    FocusSession(String),
    PeekSession(String),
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
        self.poll_swarm_action();
        if let Some(rx) = &self.swarm.refreshing {
            match rx.try_recv() {
                Ok(boards) => {
                    self.swarm.boards = boards;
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
                self.info = Some(format!("Swarm {board_id} started."));
            }
            Ok(Err(err)) => {
                self.swarm.starting = None;
                self.error.set(err);
            }
            Err(TryRecvError::Disconnected) => self.swarm.starting = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    fn poll_swarm_action(&mut self) {
        let Some(rx) = &self.swarm.action else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(note)) => {
                self.swarm.action = None;
                self.swarm.dirty = true;
                if let Some(msg) = note {
                    self.info = Some(msg);
                }
            }
            Ok(Err(err)) => {
                self.swarm.action = None;
                self.error.set(err);
            }
            Err(TryRecvError::Disconnected) => self.swarm.action = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    fn ensure_selected_board(&mut self) {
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
        let (tx, rx) = channel();
        self.swarm.refreshing = Some(rx);
        std::thread::spawn(move || {
            let summaries = db::list_boards(&data, project.as_deref());
            let mut snapshots = Vec::with_capacity(summaries.len());
            for item in summaries {
                if let Ok(dir) = db::board_dir(&data, &item.id)
                    && let Ok(snap) = events::snapshot(&dir)
                {
                    snapshots.push(snap);
                }
            }
            let _ = tx.send(snapshots);
        });
    }

    fn run_swarm_job(
        &mut self,
        job: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
    ) {
        let (tx, rx) = channel();
        self.swarm.action = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
    }

    pub(super) fn apply_swarm_act(&mut self, act: SwarmAct) {
        match act {
            SwarmAct::Refresh => self.swarm.dirty = true,
            SwarmAct::OpenNewForm => self.swarm.new_form.open = true,
            SwarmAct::CloseNewForm => self.swarm.new_form.open = false,
            SwarmAct::StartSwarm => self.start_new_swarm(),
            SwarmAct::SelectBoard(id) => {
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
                self.run_swarm_job(move || {
                    events::cancel(&dir).map_err(|e| e.to_string())?;
                    Ok(Some("Stopping swarm runner…".to_owned()))
                });
            }
            SwarmAct::Remove(id) => {
                let data = self.paths.data.clone();
                self.run_swarm_job(move || {
                    db::remove_board(&data, &id).map_err(|e| e.to_string())?;
                    Ok(Some(format!("Removed swarm {id}.")))
                });
            }
            SwarmAct::AddTask(dir) => self.submit_quick_task(dir),
            SwarmAct::PostComment(dir, key) => self.submit_comment(dir, key, false),
            SwarmAct::UnblockTask(dir, key) => self.submit_comment(dir, key, true),
            SwarmAct::Decide(dir, key) => self.submit_decision(dir, key),
            SwarmAct::ReopenTask(dir, key) => {
                self.run_swarm_job(move || {
                    let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
                    transitions::unblock_or_reopen(
                        &mut conn,
                        &UnblockInput {
                            task_key: &key,
                            actor: "owner",
                            answer: Some("Reopened by owner"),
                            mark_done: false,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(Some(format!("Task {key} returned to Ready.")))
                });
            }
            SwarmAct::FocusSession(sid) => self.go_session(&sid),
            SwarmAct::PeekSession(sid) => self.open_session_peek(&sid),
            SwarmAct::OpenWorktreeDiff(cwd) => {
                self.open_git_tab(Tab::ChangesDiff { cwd, staged: false });
            }
            SwarmAct::CopySkill => {
                self.info =
                    Some("Run `terminator-hook swarm skill` to print the agent skill.".into());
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
        });
        let launch_cfg = launch::SwarmLaunch {
            program,
            args,
            root: project.path,
            board_id: board_id.clone(),
        };
        let data = self.paths.data.clone();
        let (tx, rx) = channel();
        self.swarm.starting = Some(rx);
        std::thread::spawn(move || {
            let res = launch::start(&launch_cfg, &data).map(|mut child| {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                board_id
            });
            let _ = tx.send(res);
        });
    }

    fn submit_quick_task(&mut self, dir: PathBuf) {
        let draft = &mut self.swarm.quick_task;
        let key = draft.key.trim().to_owned();
        let brief = draft.brief.trim().to_owned();
        let role = if draft.role.trim().is_empty() {
            "worker".to_owned()
        } else {
            draft.role.trim().to_owned()
        };
        let needs: Vec<String> = draft
            .needs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if key.is_empty() || brief.is_empty() {
            self.error.set("Task key and brief are required.");
            return;
        }
        draft.key.clear();
        draft.brief.clear();
        draft.needs.clear();
        let input = CreateTask {
            key: key.clone(),
            channel: CHANNEL_WORK.to_owned(),
            role,
            brief,
            labels: BTreeMap::new(),
            needs,
            created_by: "owner".to_owned(),
        };
        self.run_swarm_job(move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            tasks::create_task(&mut conn, &input).map_err(|e| e.to_string())?;
            Ok(Some(format!("Created task {key}.")))
        });
    }

    fn submit_comment(&mut self, dir: PathBuf, key: String, unblock: bool) {
        let text = self.swarm.reply_draft.trim().to_owned();
        if text.is_empty() && !unblock {
            return;
        }
        self.swarm.reply_draft.clear();
        self.run_swarm_job(move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            if unblock {
                let answer = (!text.is_empty()).then_some(text.as_str());
                transitions::unblock_or_reopen(
                    &mut conn,
                    &UnblockInput {
                        task_key: &key,
                        actor: "owner",
                        answer,
                        mark_done: false,
                    },
                )
                .map_err(|e| e.to_string())?;
                Ok(Some(format!("Unblocked task {key}.")))
            } else {
                transitions::post_message(&mut conn, &key, "owner", &text)
                    .map_err(|e| e.to_string())?;
                Ok(None)
            }
        });
    }

    fn submit_decision(&mut self, dir: PathBuf, key: String) {
        let answer = self
            .swarm
            .decision_drafts
            .remove(&key)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if answer.is_empty() {
            self.error
                .set("Enter an answer before approving the decision.");
            return;
        }
        self.run_swarm_job(move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            transitions::unblock_or_reopen(
                &mut conn,
                &UnblockInput {
                    task_key: &key,
                    actor: "owner",
                    answer: Some(&answer),
                    mark_done: true,
                },
            )
            .map_err(|e| e.to_string())?;
            Ok(Some(format!("Answered decision {key}.")))
        });
    }
}
