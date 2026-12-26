//! Remote flow steps: one submission per step, through `remote_turn`.
use super::super::remote_turn::{Call, DaemonLink, Event, Link};
use super::{
    Ctl,
    progress::Phase,
    runner::{End, Runner},
};
use anyhow::{Context, Error, Result, ensure};
use std::{collections::BTreeMap, sync::mpsc, thread, time::Duration};
use terminator_core::{
    Paths, Project, atomic_write,
    flow::{
        Flow, Job, Step, StepStatus,
        machines::{Assignments, Turn},
    },
    id, now,
    remote::agent::{self, CallError, Target},
    worktrees,
};

#[derive(Default)]
pub(super) struct Machines {
    pub(super) assignments: Assignments,
    calls: BTreeMap<String, Call>,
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
    Ctl::connect(paths)?.capability(agent::CAPABILITY)?;
    let link = DaemonLink(paths.clone());
    let checks = assignments
        .targets
        .values()
        .map(|target| link.preflight(target))
        .collect::<Result<Vec<_>>>()?;
    for check in checks {
        check.recv()??;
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
        let turn = Turn {
            target: target.clone(),
            id: id(),
            last_report: None,
            unknown: false,
            result: None,
        };
        let run = self
            .state
            .steps
            .get_mut(&step.id)
            .context("Unknown remote step")?;
        run.session = Some(target.session.clone());
        run.started = Some(now());
        run.status = StepStatus::Running;
        run.waits_for = Some(format!("{} · Sending prompt", target.host));
        run.remote = Some(turn.clone());
        self.changed = true;
        self.save()?;
        if self.cancelled() {
            return Err(super::cancel::Cancelled.into());
        }
        let call = Call::run(&DaemonLink(self.paths.clone()), &turn, prompt)?;
        self.machines.calls.insert(step.id.clone(), call);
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
        let call = self
            .machines
            .calls
            .entry(step.to_owned())
            .or_insert_with(Call::resume);
        let event = call.poll(&DaemonLink(self.paths.clone()), turn);
        if matches!(event, Event::Waiting) {
            return None;
        }
        self.changed = true;
        let host = turn.target.host.clone();
        let end = match event {
            Event::Waiting => return None,
            Event::Running => {
                run.waits_for = Some(format!("{host} · Running"));
                return None;
            }
            Event::Unknown => {
                run.waits_for = Some(format!(
                    "{host} · Checking the original turn. The agent may still be running."
                ));
                return None;
            }
            Event::Done(report) => save_reply(&self.dir, run, &report.result)
                .map_err(|error| format!("Could not save the reply: {error}")),
            Event::Failed(report) => Err(report.error),
            Event::Refused { reason, .. } => Err(format!("{host} · {reason}")),
            Event::Ended => {
                run.exited = true;
                Err(format!("{host} · {}", CallError::Ended))
            }
            Event::Wrong(problem) => Err(format!("{host} · {problem}")),
        };
        self.machines.calls.remove(step);
        Some(end)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::flow::{CANCEL, tests::runner_without_daemon};
    use std::time::Instant;
    use terminator_core::flow::control;

    fn target() -> Target {
        Target {
            session: "s1".into(),
            host: "host".into(),
            folder: "/work".into(),
            provider: Default::default(),
            model: None,
            transport: Default::default(),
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
            runner
                .machines
                .calls
                .insert("build".into(), Call::waiting(rx));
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
        runner
            .machines
            .calls
            .insert("build".into(), Call::waiting(rx));
        runner.poll_running();
        runner.poll_running();
        let step = &runner.state.steps["build"];
        assert_eq!(step.status, StepStatus::Failed);
        assert_eq!(
            step.note.as_deref(),
            Some("host · Expected a prompt up to 128 KiB")
        );
        assert!(!step.exited && !step.retryable());
        assert_eq!(runner.machines.calls.len(), 0);
        assert_eq!(runner.phases.len(), 0);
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
        assert_eq!(runner.phases.len(), 0);
    }
}
