//! Worker pool runner loop for `terminator-hook swarm start`.
use super::{
    super::lookup::Ctl,
    notify::Notices,
    recover,
    remote::{Board, Pool},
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
        BoardConfig, CHANNEL_WORK, ClaimRequest, NewEvent, SettleInput, Task, TaskFilter,
        TaskState, db, events, placement, tasks, transitions,
    },
};

const POLL: Duration = Duration::from_millis(500);

fn renew_interval(lease_secs: u64) -> Duration {
    Duration::from_secs((lease_secs / 3).clamp(5, 60))
}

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
    remote: Pool,
    notices: Notices,
    next_worker_num: u64,
}

impl SwarmRunner {
    pub(super) fn new(
        paths: Paths,
        project: Project,
        (config, remote): (BoardConfig, Pool),
        (dir, interrupted): (PathBuf, Arc<AtomicBool>),
    ) -> Self {
        Self {
            paths,
            project,
            config,
            dir,
            interrupted,
            workers: BTreeMap::new(),
            remote,
            notices: Notices::default(),
            next_worker_num: 1,
        }
    }

    fn board(&self) -> Board<'_> {
        Board {
            dir: &self.dir,
            config: &self.config,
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
            match worker::launch_lead(
                &self.launch_ctx(),
                &lead_cmd,
                (resuming, &self.remote.names()),
            ) {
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
        self.remote.leave(&self.board());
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
        self.notices.seed(&self.dir);
        let Ok(conn) = db::open_db(&self.dir) else {
            return;
        };
        // Keep worker names unique across runs: continue after the highest
        // name any event, message, or claim mentions.
        if let Ok(actors) = events::actor_names(&conn) {
            let next = recover::next_worker_num(actors.iter().map(String::as_str));
            self.next_worker_num = self.next_worker_num.max(next);
        }
    }

    /// Claims left by an earlier runner: stops its workers that still run
    /// and returns their tasks, and the tasks of ended terminals, to the queue.
    fn recover_claims(&self) {
        let Ok(conn) = db::open_db(&self.dir) else {
            return;
        };
        let Ok(mut all) = tasks::list_tasks(&conn, &TaskFilter::default()) else {
            return;
        };
        // The pool reads the turns of remote agents again.
        let Ok(places) = placement::read_all(&conn) else {
            return;
        };
        all.retain(|task| {
            places
                .get(&task.key)
                .is_none_or(|place| place.run.is_none())
        });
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
            let board = Board {
                dir: &self.dir,
                config: &self.config,
            };
            self.remote.tick(&board, &mut self.next_worker_num);
            let lead = self.config.lead_session.as_deref();
            self.notices.send(&self.paths, &self.dir, lead);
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
        if active.last_renew.elapsed() >= renew_interval(self.config.lease_secs) {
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
                remote: None,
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

#[cfg(test)]
mod tests {
    use super::renew_interval;
    use std::time::Duration;

    #[test]
    fn renewal_interval_scales_with_lease_and_clamps() {
        assert_eq!(renew_interval(30), Duration::from_secs(10));
        assert_eq!(renew_interval(300), Duration::from_mins(1));
        assert_eq!(renew_interval(9), Duration::from_secs(5));
        assert_eq!(renew_interval(14400), Duration::from_mins(1));
    }
}
