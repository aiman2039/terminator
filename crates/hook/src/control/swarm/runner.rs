//! Worker pool runner loop for `terminator-hook swarm start`.
use super::{
    super::lookup::Ctl,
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

    pub(super) fn run(mut self) -> Result<()> {
        let _lock = events::hold_runner(&self.dir)?;
        if let Some(lead_cmd) = self.config.lead_command.clone() {
            match worker::launch_lead(&self.launch_ctx(), &lead_cmd) {
                Ok(session_id) => {
                    if let Ok(conn) = db::open_db(&self.dir) {
                        let _ = db::set_lead_session(&conn, &session_id);
                    }
                    self.config.lead_session = Some(session_id);
                }
                Err(err) => {
                    Output::line_or_drop(format_args!("Lead launch error: {err:#}"));
                }
            }
        }

        let looped = self.run_loop();
        self.stop_background_jobs();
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

    fn stop_background_jobs(&mut self) {
        for active in self.workers.values_mut() {
            active.stop_job_if_any();
        }
        self.workers.clear();
    }
}
