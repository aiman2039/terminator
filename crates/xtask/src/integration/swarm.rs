//! Swarm Stop and Remove against a real daemon and real PTYs. The fixture
//! agent completes its task and stays open, as interactive agents do; no
//! real agent runs.
use super::super::harness::{Harness, Process, bin, id, output, session_closed, wait_child};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};
use terminator_core::{quote, signals};

pub fn swarm() -> Result<()> {
    let h = Harness::new()?;
    h.setup()?;
    let project = h.project("swarm-project")?;
    let agent = h.root.join("fixture-agent");
    let hook = bin().join("terminator-hook");
    fs::write(
        &agent,
        format!(
            "{} swarm complete \"$TERMINATOR_SWARM_BOARD\" \"$TERMINATOR_SWARM_TASK\" --actor \"$TERMINATOR_SWARM_ACTOR\" --data-dir {}\nexec sleep 600\n",
            quote(&hook.to_string_lossy()),
            quote(&h.root.to_string_lossy()),
        ),
    )?;
    let worker = format!("sh {}", quote(&agent.to_string_lossy()));
    let case = Case {
        h: &h,
        project: &project,
        worker,
    };

    let (mut runner, session) = case.settled("swarm-live")?;
    case.run(&["stop", "swarm-live"])?;
    wait_child(&mut runner.0, Duration::from_secs(20))?;
    case.closed(&session, "Stop with a live runner")?;

    let (runner, session) = case.settled("swarm-gone")?;
    kill(runner)?;
    case.run(&["stop", "swarm-gone"])?;
    case.closed(&session, "Stop after the runner was killed")?;

    let (runner, session) = case.settled("swarm-removed")?;
    kill(runner)?;
    case.run(&["remove", "swarm-removed"])?;
    case.closed(&session, "Remove after the runner was killed")?;
    println!(
        "{}",
        json!({"swarm_stop_ends_settled_workers":true,"swarm_stop_without_runner":true,"swarm_remove_ends_workers":true})
    );
    Ok(())
}

fn kill(mut runner: Process) -> Result<()> {
    signals::signal_process(runner.0.id(), signals::ProcSignal::Kill)?;
    wait_child(&mut runner.0, Duration::from_secs(10))?;
    Ok(())
}

struct Case<'a> {
    h: &'a Harness,
    project: &'a Value,
    worker: String,
}

impl Case<'_> {
    fn run(&self, args: &[&str]) -> Result<Value> {
        let mut command = self.h.command("terminator-hook");
        command.arg("swarm").args(args);
        Ok(serde_json::from_slice(&output(command)?)?)
    }

    /// Starts a board and runs one task to its end. Gives the runner and the
    /// worker's terminal, which must still be open.
    fn settled(&self, board: &str) -> Result<(Process, String)> {
        let mut command = self.h.command("terminator-hook");
        command
            .args(["swarm", "start", "--board", board, "--lead", ""])
            .args(["--goal", "Fixture", "--no-worktree"])
            .args(["--worker", &self.worker])
            .arg(id(self.project))
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        let runner = Process(command.spawn().context("swarm start did not run")?);
        until("the board", || Ok(self.run(&["status", board]).ok()))?;
        self.run(&["create", board, "--key", "t1", "--text", "Fixture task"])?;
        let session = until("the settled task", || {
            let tasks = self.run(&["tasks", board])?;
            let field = |name: &str| {
                tasks
                    .pointer(&format!("/tasks/0/{name}"))
                    .and_then(Value::as_str)
            };
            Ok((field("state") == Some("done"))
                .then(|| field("session_id").map(str::to_owned))
                .flatten())
        })?;
        // Let the runner see the settled task and drop its worker.
        thread::sleep(Duration::from_millis(1500));
        ensure!(
            !session_closed(&self.h.state()?, &session),
            "The fixture agent did not stay open"
        );
        Ok((runner, session))
    }

    fn closed(&self, session: &str, what: &str) -> Result<()> {
        until(&format!("{what} to end the worker terminal"), || {
            Ok(session_closed(&self.h.state()?, session).then_some(()))
        })
    }
}

fn until<T>(what: &str, mut check: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let start = Instant::now();
    loop {
        if let Some(found) = check()? {
            return Ok(found);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(20),
            "Timed out waiting for {what}"
        );
        thread::sleep(Duration::from_millis(100));
    }
}
