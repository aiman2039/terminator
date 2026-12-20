//! Worker pool runner loop for `terminator-hook swarm start`.
use super::{
    super::lookup::Ctl,
    recover,
    worker::{self, ActiveWorker, LaunchCtx},
};
use crate::output::Output;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use terminator_core::{
    Paths, Project, Request, rpc,
    swarm::{
        BoardConfig, CHANNEL_DECISIONS, CHANNEL_WORK, ClaimRequest, NewEvent, SettleInput, Task,
        TaskFilter, TaskState, db, events, tasks, transitions,
    },
};

const POLL: Duration = Duration::from_millis(500);
const RENEW_INTERVAL: Duration = Duration::from_mins(1);

/// Registers SIGINT, SIGTERM, and SIGHUP handlers that cancel the swarm runner.
pub(super) fn interrupt_flag() -> Result<Arc<AtomicBool>> {
    let interrupted = Arc::new(AtomicBool::new(false));
    for signal in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        #[cfg(unix)]
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&interrupted))?;
    }
    Ok(interrupted)
}

pub(super) struct SwarmRunner {
    pub(super) paths: Paths,
    pub(super) project: Project,
    pub(super) config: BoardConfig,
    pub(super) dir: PathBuf,
    interrupted: Arc<AtomicBool>,
    workers: BTreeMap<String, ActiveWorker>,
    notified_decisions: BTreeSet<String>,
    notified_failures: BTreeSet<String>,
    notified_finished: bool,
    next_worker_num: u64,
}

impl SwarmRunner {
    pub(super) fn new(
        paths: Paths,
        project: Project,
        config: BoardConfig,
        (dir, interrupted): (PathBuf, Arc<AtomicBool>),
    ) -> Self {
        Self {
            paths,
            project,
            config,
            dir,
            interrupted,
            workers: BTreeMap::new(),
            notified_decisions: BTreeSet::new(),
            notified_failures: BTreeSet::new(),
            notified_finished: false,
            next_worker_num: 1,
        }
    }

    fn launch_ctx(&self) -> LaunchCtx<'_> {
        LaunchCtx {
            paths: &self.paths,
            project: &self.project,
            config: &self.config,
            dir: &self.dir,
        }
    }

    /// Runs until cancelled. `_lock` is the board's held `runner.lock`.
    pub(super) fn run(mut self, _lock: std::fs::File) -> Result<()> {
        // Names first: releasing claims forgets who held them.
        self.seed_notified();
        self.recover_claims();
        let resuming = self.config.lead_session.is_some();
        if let Some(lead_cmd) = self.config.lead_command.clone()
            && !self.lead_alive()
        {
            match worker::launch_lead(&self.launch_ctx(), &lead_cmd, resuming) {
                Ok(session_id) => {
                    if let Ok(conn) = db::open_db(&self.dir) {
                        let _ = db::set_lead_session(&conn, &session_id);
                    }
                    self.config.lead_session = Some(session_id);
                }
                Err(err) => {
                    Output::line_or_drop(format_args!("Lead launch error: {err:#}"));
                    self.record_lead_failure(&format!("{err:#}"));
                }
            }
        }

        let looped = self.run_loop();
        let mine: Vec<String> = self.workers.keys().cloned().collect();
        self.stop_background_jobs();
        self.release_claims(&mine);
        if let Ok(conn) = db::open_db(&self.dir) {
            let _ = db::set_ended(&conn, true);
            let _ = events::record_event(
                &conn,
                &NewEvent {
                    event_type: "swarm_stopped",
                    channel: CHANNEL_WORK,
                    task_key: None,
                    actor: "system",
                    summary: "Swarm runner stopped",
                },
            );
        }
        looped
    }

    fn lead_alive(&self) -> bool {
        let Some(sid) = self.config.lead_session.as_deref() else {
            return false;
        };
        Ctl::snapshot(&self.paths).is_ok_and(|state| {
            state
                .sessions
                .iter()
                .any(|s| s.id == sid && s.lifecycle.live())
        })
    }

    fn record_lead_failure(&self, err: &str) {
        if let Ok(conn) = db::open_db(&self.dir) {
            let _ = events::record_event(
                &conn,
                &NewEvent {
                    event_type: events::LEAD_FAILED,
                    channel: CHANNEL_WORK,
                    task_key: None,
                    actor: "system",
                    summary: &format!(
                        "Lead agent did not start: {}",
                        terminator_core::one_line(err)
                    ),
                },
            );
        }
    }

    /// Failures, decisions, and a finish from before a resume were already
    /// announced, and earlier workers' names are taken.
    fn seed_notified(&mut self) {
        let Ok(conn) = db::open_db(&self.dir) else {
            return;
        };
        // Keep worker names unique across runs: continue after the highest
        // name any event, message, or claim mentions.
        if let Ok(actors) = events::actor_names(&conn) {
            let next = recover::next_worker_num(actors.iter().map(String::as_str));
            self.next_worker_num = self.next_worker_num.max(next);
        }
        let Ok(all) = tasks::list_tasks(&conn, &TaskFilter::default()) else {
            return;
        };
        self.notified_finished = board_finished(&all);
        for task in all {
            match task.state {
                TaskState::Failed => {
                    self.notified_failures.insert(task.key);
                }
                TaskState::Blocked if task.channel == CHANNEL_DECISIONS => {
                    self.notified_decisions.insert(task.key);
                }
                _ => {}
            }
        }
    }

    /// Claims left by an earlier runner: stops its workers that still run
    /// and returns their tasks, and the tasks of ended terminals, to the queue.
    fn recover_claims(&self) {
        let Ok(conn) = db::open_db(&self.dir) else {
            return;
        };
        let Ok(all) = tasks::list_tasks(&conn, &TaskFilter::default()) else {
            return;
        };
        drop(conn);
        if all.iter().all(|t| t.state != TaskState::Claimed) {
            return;
        }
        let live: Option<BTreeSet<String>> = Ctl::snapshot(&self.paths).ok().map(|state| {
            state
                .sessions
                .iter()
                .filter(|s| s.lifecycle.live())
                .map(|s| s.id.clone())
                .collect()
        });
        let plan = recover::plan(&all, live.as_ref());
        for session in plan.stop {
            let _ = rpc(&self.paths, Request::Stop { session });
        }
        self.release_claims(&plan.release);
    }

    fn release_claims(&self, keys: &[String]) {
        if keys.is_empty() {
            return;
        }
        if let Ok(mut conn) = db::open_db(&self.dir) {
            let _ = tasks::release_claims(&mut conn, keys);
        }
    }

    fn cancelled(&self) -> bool {
        self.interrupted.load(Ordering::Relaxed) || events::is_cancelled(&self.dir)
    }

    fn run_loop(&mut self) -> Result<()> {
        while !self.cancelled() {
            self.sync_limit();
            self.expire_stale_leases();
            self.poll_workers();
            self.fill_worker_pool();
            self.notify_new_decisions();
            self.notify_progress();
            std::thread::sleep(POLL);
        }
        Ok(())
    }

    fn sync_limit(&mut self) {
        if let Some(limit) = events::read_pool_limit(&self.dir)
            && limit != self.config.max_workers
        {
            self.config.max_workers = limit;
            if let Ok(conn) = db::open_db(&self.dir) {
                let _ = db::set_max_workers(&conn, limit);
            }
        }
    }

    fn expire_stale_leases(&self) {
        if let Ok(mut conn) = db::open_db(&self.dir) {
            let _ = tasks::expire_leases(&mut conn);
        }
    }

    fn poll_workers(&mut self) {
        if self.workers.is_empty() {
            return;
        }
        let needs_snapshot = self.workers.values().any(ActiveWorker::uses_session);
        let snapshot = needs_snapshot
            .then(|| Ctl::snapshot(&self.paths).ok())
            .flatten();
        let keys: Vec<String> = self.workers.keys().cloned().collect();
        for key in keys {
            if self.poll_one_worker(&key, snapshot.as_ref()) {
                self.workers.remove(&key);
            }
        }
    }

    fn poll_one_worker(&mut self, key: &str, snapshot: Option<&terminator_core::State>) -> bool {
        let Ok(mut conn) = db::open_db(&self.dir) else {
            return false;
        };
        let Ok(task) = tasks::get_task(&conn, key) else {
            return true;
        };
        if task.state != TaskState::Claimed {
            if let Some(active) = self.workers.get_mut(key) {
                active.stop_job_if_any();
            }
            return true;
        }
        let Some(active) = self.workers.get_mut(key) else {
            return true;
        };
        if active.last_renew.elapsed() >= RENEW_INTERVAL {
            let _ = tasks::renew_lease(&mut conn, key, &active.actor, self.config.lease_secs);
            active.last_renew = Instant::now();
        }
        match active.poll(snapshot) {
            None => false,
            Some(Ok(note)) => {
                let _ = transitions::settle_task(
                    &mut conn,
                    &SettleInput {
                        task_key: key,
                        done: true,
                        actor: &active.actor,
                        note: note.as_deref(),
                    },
                );
                true
            }
            Some(Err(reason)) => {
                let _ = transitions::settle_task(
                    &mut conn,
                    &SettleInput {
                        task_key: key,
                        done: false,
                        actor: &active.actor,
                        note: Some(&reason),
                    },
                );
                true
            }
        }
    }

    fn fill_worker_pool(&mut self) {
        let limit = usize::try_from(self.config.max_workers).unwrap_or(1);
        while self.workers.len() < limit && !self.cancelled() {
            let actor = format!("worker-{}", self.next_worker_num);
            let Ok(mut conn) = db::open_db(&self.dir) else {
                break;
            };
            let req = ClaimRequest {
                channel: CHANNEL_WORK.to_owned(),
                role: None,
                actor: actor.clone(),
                lease_secs: self.config.lease_secs,
                worktree_name: None,
            };
            let Ok(Some(task)) = tasks::claim_next(&mut conn, &req) else {
                break;
            };
            self.next_worker_num = self.next_worker_num.saturating_add(1);
            self.start_claimed_task(task, actor);
        }
    }

    fn start_claimed_task(&mut self, task: Task, actor: String) {
        let launched = worker::launch_worker(&self.launch_ctx(), &task, &actor);
        match launched {
            Ok(active) => {
                Output::line_or_drop(format_args!(
                    "{}: assigned {} -> {}",
                    self.config.id, task.key, actor
                ));
                self.workers.insert(task.key, active);
            }
            Err(err) => {
                if let Ok(mut conn) = db::open_db(&self.dir) {
                    let msg = format!("Failed to start worker: {err:#}");
                    let _ = transitions::settle_task(
                        &mut conn,
                        &SettleInput {
                            task_key: &task.key,
                            done: false,
                            actor: &actor,
                            note: Some(&msg),
                        },
                    );
                }
            }
        }
    }

    fn notify_new_decisions(&mut self) {
        let Ok(conn) = db::open_db(&self.dir) else {
            return;
        };
        let filter = TaskFilter {
            channel: Some(CHANNEL_DECISIONS.to_owned()),
            state: Some(TaskState::Blocked),
            role: None,
            label: None,
        };
        let Ok(decisions) = tasks::list_tasks(&conn, &filter) else {
            return;
        };
        let Some(lead_sid) = self.config.lead_session.clone() else {
            return;
        };
        for task in decisions {
            if !self.notified_decisions.insert(task.key.clone()) {
                continue;
            }
            let body = task
                .block_reason
                .as_deref()
                .unwrap_or(&task.brief)
                .to_owned();
            let _ = rpc(
                &self.paths,
                Request::TerminalNotify {
                    session: lead_sid.clone(),
                    title: format!("Swarm decision: {}", task.key),
                    body,
                },
            );
        }
    }

    /// Tells the owner, through the lead's terminal, when a task fails and
    /// when every task has ended. Each is sent once per runner.
    fn notify_progress(&mut self) {
        let Ok(conn) = db::open_db(&self.dir) else {
            return;
        };
        let Ok(all) = tasks::list_tasks(&conn, &TaskFilter::default()) else {
            return;
        };
        let mut notes = Vec::new();
        for task in all.iter().filter(|t| t.state == TaskState::Failed) {
            if self.notified_failures.insert(task.key.clone()) {
                notes.push((
                    format!("Swarm task failed: {}", task.key),
                    task.result_note.clone().unwrap_or_default(),
                ));
            }
        }
        let finished = board_finished(&all);
        if finished && !self.notified_finished {
            let failed = all.iter().filter(|t| t.state == TaskState::Failed).count();
            notes.push((
                format!("Swarm {} finished", self.config.name),
                format!("{} tasks ended, {failed} failed.", all.len()),
            ));
        }
        // New work after a finish earns a new notice.
        self.notified_finished = finished;
        let Some(lead_sid) = self.config.lead_session.clone() else {
            return;
        };
        for (title, body) in notes {
            let _ = rpc(
                &self.paths,
                Request::TerminalNotify {
                    session: lead_sid.clone(),
                    title,
                    body,
                },
            );
        }
    }

    /// Ends every agent this runner started: background jobs, worker
    /// terminals, and the lead. Their worktrees and terminal output stay.
    fn stop_background_jobs(&mut self) {
        let mut sessions: Vec<String> = self
            .workers
            .values()
            .filter_map(ActiveWorker::session_id)
            .map(str::to_owned)
            .collect();
        sessions.extend(self.config.lead_session.clone());
        for active in self.workers.values_mut() {
            active.stop_job_if_any();
        }
        self.workers.clear();
        for session in sessions {
            // An agent the user already closed answers "Session ended".
            let _ = rpc(&self.paths, Request::Stop { session });
        }
    }
}

/// True when the board has tasks and every one is done or failed.
fn board_finished(all: &[Task]) -> bool {
    !all.is_empty()
        && all
            .iter()
            .all(|t| matches!(t.state, TaskState::Done | TaskState::Failed))
}
