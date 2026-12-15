//! One submission per remote step. Lost replies cause read-only polls for
//! the same turn, never another Run. Network I/O stays off the runner loop.
use super::{
    Ctl,
    progress::Phase,
    runner::{End, Runner},
};
use anyhow::{Context, Error, Result, ensure};
use std::{
    collections::BTreeMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use terminator_core::{
    Paths, Project, atomic_write,
    flow::{
        Flow, Job, Step, StepStatus,
        machines::{Assignments, Turn},
    },
    id, now,
    remote::agent::{self, Action, CallError, Report, Target},
    worktrees,
};

type Reply = Result<Report, CallError>;

fn session_ended(state: &terminator_core::State, session: &str) -> bool {
    match state.sessions.iter().find(|s| s.id == session) {
        Some(s) => !s.lifecycle.live(),
        None => state.generations.iter().all(|owner| owner.error.is_none()),
    }
}

#[derive(Default)]
pub(super) struct Machines {
    pub(super) assignments: Assignments,
    requests: BTreeMap<String, mpsc::Receiver<Reply>>,
    checked: BTreeMap<String, Instant>,
}

fn send(paths: &Paths, session: &str, action: Action) -> Result<mpsc::Receiver<Reply>> {
    let (tx, rx) = mpsc::channel();
    let paths = paths.clone();
    let session = session.to_owned();
    thread::Builder::new()
        .name("flow-agent".into())
        .spawn(move || {
            let reply = match agent::request(&paths, &session, action) {
                Err(CallError::Uncertain(_))
                    if Ctl::snapshot(&paths).is_ok_and(|s| session_ended(&s, &session)) =>
                {
                    Err(CallError::Ended)
                }
                other => other,
            };
            let _ = tx.send(reply);
        })?;
    Ok(rx)
}

pub(super) fn parse(json: Option<&str>) -> Result<Assignments> {
    let Some(json) = json else {
        return Ok(Assignments::default());
    };
    let assignments: Assignments = serde_json::from_str(json)?;
    ensure!(
        (1..=16).contains(&assignments.targets.len()),
        "Select 1 to 16 remote agents"
    );
    Ok(assignments)
}

fn verify(paths: &Paths, project: &Project, flow: &Flow, assignments: &Assignments) -> Result<()> {
    let head = worktrees::resolve_start(&project.path, "HEAD")?;
    assignments.validate(flow, &head).map_err(Error::msg)?;
    let ctl = Ctl::connect(paths)?;
    ctl.capability(agent::CAPABILITY)?;
    let mut checks = Vec::new();
    for target in assignments.targets.values() {
        let session = ctl
            .state
            .sessions
            .iter()
            .find(|s| {
                s.id == target.session
                    && s.lifecycle.live()
                    && s.remote.as_ref().is_some_and(|r| r.agent)
            })
            .context("Remote session ended")?;
        checks.push((
            session,
            target,
            send(paths, &target.session, Action::Preflight)?,
        ));
    }
    for (session, target, rx) in checks {
        let report = rx.recv()??;
        ensure!(
            report.target(session).as_ref() == Some(target),
            "Verify the agent on {} again",
            target.host
        );
    }
    Ok(())
}

impl Runner {
    pub(super) fn with_machines(mut self, assignments: Assignments) -> Self {
        self.machines.assignments = assignments;
        self
    }

    /// Publish the locked run before Git or remote checks. Only the runner
    /// can dispatch work, so a cancelled check cannot start a step later.
    pub(super) fn preflight(&mut self) -> Result<()> {
        let targets = &self.machines.assignments.targets;
        if targets.is_empty() || self.cancelled() {
            return self.save();
        }
        for (id, target) in targets {
            let step = self
                .state
                .steps
                .get_mut(id)
                .context("Unknown remote step")?;
            step.waits_for = Some(format!("Checking agent on {}", target.host));
        }
        self.save()?;
        let (tx, rx) = mpsc::channel();
        let paths = self.paths.clone();
        let project = self.project.clone();
        let flow = self.flow.clone();
        let assignments = self.machines.assignments.clone();
        thread::Builder::new()
            .name("flow-preflight".into())
            .spawn(move || {
                let _ = tx.send(verify(&paths, &project, &flow, &assignments));
            })?;
        self.wait_for_checks(&rx)
    }

    fn wait_for_checks(&mut self, rx: &mpsc::Receiver<Result<()>>) -> Result<()> {
        let result = loop {
            if self.cancelled() {
                return Ok(());
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(result) => break result,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(error) => break Err(error.into()),
            }
        };
        self.changed = true;
        for id in self.machines.assignments.targets.keys() {
            if let Some(step) = self.state.steps.get_mut(id) {
                step.waits_for = None;
            }
            if let Err(error) = &result {
                self.state
                    .fail(id, format!("Remote checks failed: {error:#}"));
            }
        }
        result
    }

    pub(super) fn start_remote(&mut self, step: &Step, target: Target) -> Result<Phase> {
        ensure!(
            self.picked_worktree_for(step).is_none(),
            "The winning worktree is local."
        );
        let prompt = self
            .step_prompt(step, None)?
            .context("Missing remote agent prompt")?;
        let turn = id();
        let run = self
            .state
            .steps
            .get_mut(&step.id)
            .context("Unknown remote step")?;
        run.session = Some(target.session.clone());
        run.started = Some(now());
        run.status = StepStatus::Running;
        run.waits_for = Some(format!("{} · Sending prompt", target.host));
        run.remote = Some(Turn {
            target: target.clone(),
            id: turn.clone(),
            last_report: None,
            unknown: false,
            result: None,
        });
        self.changed = true;
        self.save()?;
        if self.cancelled() {
            return Err(super::cancel::Cancelled.into());
        }
        let request = Action::Run {
            target: target.clone(),
            turn,
            prompt,
        };
        let rx = send(&self.paths, &target.session, request)?;
        self.machines.requests.insert(step.id.clone(), rx);
        Ok(Phase::Remote)
    }

    pub(super) fn poll_remote(&mut self, step: &str) -> End {
        let since = self.phases.get(step)?.1;
        if self.step_limit.is_some_and(|limit| since.elapsed() > limit) {
            return Some(Err(
                "Unknown. Time limit reached. Check the original agent before sending more work."
                    .into(),
            ));
        }
        let run = self.state.steps.get_mut(step)?;
        let turn = run.remote.as_mut()?;
        let Some(rx) = self.machines.requests.get(step) else {
            let delay = Duration::from_secs(3);
            if self
                .machines
                .checked
                .get(step)
                .is_some_and(|at| at.elapsed() < delay)
            {
                return None;
            }
            let poll = Action::Poll {
                turn: turn.id.clone(),
            };
            match send(&self.paths, &turn.target.session, poll) {
                Ok(rx) => {
                    self.machines.requests.insert(step.into(), rx);
                }
                Err(_) => return Some(Err("Unknown. Check the original agent.".into())),
            }
            return None;
        };
        let reply = match rx.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err(CallError::Uncertain("No reply".into())),
        };
        self.machines.requests.remove(step);
        self.machines.checked.insert(step.into(), Instant::now());
        self.changed = true;
        let host = &turn.target.host;
        let report = match reply {
            Ok(report) => report,
            Err(CallError::Uncertain(_)) => {
                turn.unknown = true;
                run.waits_for = Some(format!(
                    "{host} · Checking the original turn. The agent may still be running."
                ));
                return None;
            }
            Err(error) => {
                turn.unknown = false;
                run.exited = matches!(error, CallError::Ended);
                return Some(Err(format!("{host} · {error}")));
            }
        };
        if !matches_turn(&report, turn) {
            return Some(Err(format!(
                "{host} · Wrong agent or turn. Check the original session."
            )));
        }
        turn.last_report = Some(now());
        turn.unknown = false;
        match report.phase {
            agent::Phase::Running => {
                run.waits_for = Some(format!("{host} · Running"));
                None
            }
            agent::Phase::Done if !report.result.is_empty() => Some(
                save_reply(&self.dir, run, &report.result)
                    .map_err(|error| format!("Could not save the reply: {error}")),
            ),
            agent::Phase::Failed => Some(Err(report.error)),
            _ => Some(Err(
                "Unexpected agent state. Check the original session.".into()
            )),
        }
    }
}

fn save_reply(
    dir: &std::path::Path,
    run: &mut terminator_core::flow::StepRun,
    text: &str,
) -> Result<()> {
    let turn = run.remote.as_mut().context("Missing remote turn")?;
    let jobs = dir.join(terminator_core::flow::job::JOBS);
    std::fs::create_dir_all(&jobs)?;
    ensure!(jobs.symlink_metadata()?.is_dir(), "Invalid jobs directory");
    let path = Job::file(dir, &turn.id, "md");
    atomic_write(&path, text.as_bytes())?;
    turn.result = Some(path);
    run.note = Some(text.chars().take(super::progress::MAX_RESULT).collect());
    Ok(())
}

fn matches_turn(report: &Report, turn: &Turn) -> bool {
    report.verified()
        && report.challenge == turn.target.challenge
        && report.turn == turn.id
        && report.session == turn.target.session
        && report.thread == turn.target.thread
        && report.provider == Some(turn.target.provider)
        && report.head == turn.target.head
        && report.folder == turn.target.folder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::flow::{CANCEL, tests::runner_without_daemon};
    use terminator_core::flow::control;

    fn target() -> Target {
        Target {
            session: "s1".into(),
            host: "host".into(),
            folder: "/work".into(),
            provider: Default::default(),
            challenge: "challenge".into(),
            head: "base".into(),
            thread: "conversation".into(),
        }
    }

    #[test]
    fn a_lost_reply_keeps_the_turn_but_an_ended_session_releases_the_slot() {
        let (_data, _, mut runner, _) = runner_without_daemon();
        runner.running_command("build", "s1");
        runner
            .phases
            .insert("build".into(), (Phase::Remote, Instant::now()));
        let id = id();
        runner.state.steps.get_mut("build").unwrap().remote = Some(Turn {
            target: target(),
            id: id.clone(),
            last_report: None,
            unknown: false,
            result: None,
        });
        for error in [CallError::Uncertain("temporary".into()), CallError::Ended] {
            let ended = matches!(error, CallError::Ended);
            let (tx, rx) = mpsc::channel();
            tx.send(Err(error)).unwrap();
            runner.machines.requests.insert("build".into(), rx);
            runner.poll_running();
            let step = &runner.state.steps["build"];
            assert_eq!(step.remote.as_ref().unwrap().id, id);
            assert_eq!(step.remote.as_ref().unwrap().unknown, !ended);
            assert_eq!(step.exited, ended);
            assert_eq!(runner.phases.contains_key("build"), !ended);
            assert_eq!(
                step.status,
                if ended {
                    StepStatus::Failed
                } else {
                    StepStatus::Running
                }
            );
            assert!(!step.retryable());
        }
    }

    #[test]
    fn refusal_fails_once_and_preserves_the_reason() {
        let (_data, _, mut runner, _) = runner_without_daemon();
        runner.running_command("build", "s1");
        runner
            .phases
            .insert("build".into(), (Phase::Remote, Instant::now()));
        runner.state.steps.get_mut("build").unwrap().remote = Some(Turn {
            target: target(),
            id: id(),
            last_report: None,
            unknown: false,
            result: None,
        });
        let (tx, rx) = mpsc::channel();
        tx.send(Err(CallError::Refused(
            "Expected a prompt up to 128 KiB".into(),
        )))
        .unwrap();
        runner.machines.requests.insert("build".into(), rx);
        runner.poll_running();
        runner.poll_running();
        let step = &runner.state.steps["build"];
        assert_eq!(step.status, StepStatus::Failed);
        assert_eq!(
            step.note.as_deref(),
            Some("host · Expected a prompt up to 128 KiB")
        );
        assert!(!step.exited && !step.retryable());
        assert!(runner.machines.requests.is_empty() && runner.phases.is_empty());
    }

    #[test]
    fn failed_preflight_publishes_a_stopped_run_without_dispatch() {
        let (_data, dir, mut runner, _) = runner_without_daemon();
        runner
            .machines
            .assignments
            .targets
            .insert("build".into(), target());
        assert!(runner.run().is_err());
        let state = control::read_state(&dir).unwrap();
        assert!(state.ended);
        assert_eq!(state.status("build"), StepStatus::Failed);
        assert!(
            state.steps["build"]
                .note
                .as_ref()
                .unwrap()
                .contains("Remote checks failed")
        );
        assert!(state.steps.values().all(|step| step.started.is_none()));
    }

    #[test]
    fn cancellation_stops_waiting_for_a_slow_preflight() {
        let (_data, dir, mut runner, _) = runner_without_daemon();
        let (_tx, rx) = mpsc::channel();
        std::fs::write(dir.join(CANCEL), "").unwrap();
        runner.wait_for_checks(&rx).unwrap();
        assert!(runner.cancelled());
        assert!(runner.phases.is_empty());
    }
}
