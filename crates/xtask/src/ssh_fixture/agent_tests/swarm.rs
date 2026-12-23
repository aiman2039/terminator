//! A swarm with two agents on one SSH host. Every task needs a task that
//! ran on that host, so the runner never starts a local worker here.
use super::*;
use std::path::PathBuf;
use terminator_core::swarm::{
    CHANNEL_WORK, ClaimRequest, CreateTask, SettleInput, Task, TaskState, db, events,
    placement::{self, RemoteAgent, RemoteClaim, Roles},
    tasks, transitions,
};

const BOARD: &str = "remote";

pub(super) struct Swarm<'a> {
    h: &'a Harness,
    bin: PathBuf,
    dir: PathBuf,
}

impl<'a> Swarm<'a> {
    /// `swarm start --remote` on an empty board without a lead, then Stop,
    /// then a finished task that ran on the host.
    pub(super) fn start(h: &'a Harness, project: &str, targets: &[agent::Target]) -> Result<Self> {
        let exe = std::env::current_exe()?;
        let bin = exe.parent().unwrap().parent().unwrap().to_owned();
        let dir = h.root.join(terminator_core::swarm::SWARM_DIR).join(BOARD);
        let swarm = Self { h, bin, dir };
        let remote = serde_json::to_string(targets)?;
        let mut runner = swarm.run(&[
            "start",
            project,
            "--goal",
            "Fixture",
            "--board",
            BOARD,
            "--lead",
            "",
            "--worker",
            "codex --model gpt-test",
            "--workers",
            "1",
            "--remote",
            &remote,
        ])?;
        h.wait(|_| events::runner_alive(&swarm.dir), 20)?;
        swarm.stop(&mut runner)?;
        swarm.seed()?;
        Ok(swarm)
    }

    fn run(&self, args: &[&str]) -> Result<Process> {
        let mut command = std::process::Command::new(self.bin.join("terminator-hook"));
        command
            .arg("swarm")
            .args(args)
            .envs(&self.h.env)
            .env_remove("TERMINATOR_SESSION_ID")
            .env_remove("TERMINATOR_SESSION_TOKEN")
            .env_remove("TERMINATOR_RUNTIME_DIR")
            .stdin(Stdio::null());
        Ok(Process(command.spawn()?))
    }

    pub(super) fn resume(&self) -> Result<Process> {
        self.run(&["resume", BOARD])
    }

    pub(super) fn stop(&self, runner: &mut Process) -> Result<()> {
        events::cancel(&self.dir)?;
        let status = wait_child(&mut runner.0, Duration::from_secs(15))?;
        ensure!(status.success(), "The runner failed: {status}");
        Ok(())
    }

    fn seed(&self) -> Result<()> {
        self.add("seed", &[])?;
        let mut conn = db::open_db(&self.dir)?;
        let worker = placement::workers(&conn)?.into_iter().next();
        let agent = RemoteAgent {
            worker: worker.context("no remote worker on the board")?,
            roles: Roles {
                worker: true,
                reviewer: false,
            },
        };
        let claim = ClaimRequest {
            channel: CHANNEL_WORK.into(),
            role: None,
            actor: "remote-1".into(),
            lease_secs: 30,
            worktree_name: None,
            remote: Some(RemoteClaim {
                agent,
                turn: terminator_core::id(),
            }),
        };
        tasks::claim_next(&mut conn, &claim)?.context("seed not claimed")?;
        transitions::settle_task(
            &mut conn,
            &SettleInput {
                task_key: "seed",
                done: true,
                actor: "remote-1",
                note: None,
            },
        )?;
        let mut run = placement::read(&conn, "seed")?.run.context("no turn")?;
        run.finished = true;
        placement::save_run(&conn, "seed", &run)?;
        Ok(())
    }

    pub(super) fn add(&self, key: &str, needs: &[&str]) -> Result<()> {
        let task = CreateTask {
            key: key.into(),
            channel: CHANNEL_WORK.into(),
            role: "worker".into(),
            // The fake agent works for some seconds on this line.
            brief: "hold".into(),
            labels: Default::default(),
            needs: needs.iter().map(|need| (*need).to_owned()).collect(),
            created_by: "lead".into(),
        };
        tasks::create_task(&mut db::open_db(&self.dir)?, &task)?;
        Ok(())
    }

    pub(super) fn task(&self, key: &str) -> Result<Task> {
        Ok(tasks::get_task(&db::open_db(&self.dir)?, key)?)
    }

    pub(super) fn wait(&self, key: &str, state: TaskState) -> Result<Task> {
        let waited = self
            .h
            .wait(|_| self.task(key).is_ok_and(|task| task.state == state), 45);
        let task = self.task(key)?;
        ensure!(waited.is_ok(), "{key} is not {state:?}: {task:?}");
        Ok(task)
    }
}
