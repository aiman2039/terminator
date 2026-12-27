//! Detached launcher for `terminator-hook swarm start`: runs in its own
//! session so the swarm worker pool continues when the GUI closes.
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};
use terminator_core::{
    remote::agent::Target,
    swarm::{DB_FILE, SWARM_DIR},
};

const LOGS: &str = "swarm-logs";
const START_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(100);

/// Parameters for launching one detached swarm runner process.
#[derive(Clone, Debug)]
pub(crate) struct SwarmLaunch {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) root: PathBuf,
    pub(crate) board_id: String,
}

/// Inputs from the GUI New Swarm form to construct `terminator-hook swarm start` args.
pub(crate) struct LaunchSpec<'a> {
    pub(crate) data: &'a Path,
    pub(crate) runtime: &'a Path,
    pub(crate) project_id: &'a str,
    pub(crate) board_id: &'a str,
    pub(crate) name: &'a str,
    pub(crate) goal: &'a str,
    pub(crate) lead: &'a str,
    pub(crate) worker: &'a str,
    pub(crate) reviewer: &'a str,
    pub(crate) workers: u32,
    pub(crate) lease_secs: u64,
    pub(crate) auto_worktree: bool,
    pub(crate) remote: &'a [Target],
}

/// Builds argv for `terminator-hook swarm start` without invoking any shell.
pub(crate) fn runner_args(spec: &LaunchSpec<'_>) -> Vec<String> {
    let mut args = vec![
        "swarm".to_owned(),
        "start".to_owned(),
        "--data-dir".to_owned(),
        spec.data.to_string_lossy().into_owned(),
        "--runtime-dir".to_owned(),
        spec.runtime.to_string_lossy().into_owned(),
        "--board".to_owned(),
        spec.board_id.to_owned(),
        "--goal".to_owned(),
        spec.goal.to_owned(),
        "--lead".to_owned(),
        spec.lead.to_owned(),
        "--worker".to_owned(),
        spec.worker.to_owned(),
        "--workers".to_owned(),
        spec.workers.to_string(),
        "--lease".to_owned(),
        spec.lease_secs.to_string(),
    ];
    if !spec.name.trim().is_empty() {
        args.push("--name".to_owned());
        args.push(spec.name.trim().to_owned());
    }
    if !spec.reviewer.trim().is_empty() {
        args.push("--reviewer".to_owned());
        args.push(spec.reviewer.trim().to_owned());
    }
    if !spec.auto_worktree {
        args.push("--no-worktree".to_owned());
    }
    if !spec.remote.is_empty()
        && let Ok(json) = serde_json::to_string(spec.remote)
    {
        args.push(format!("--remote={json}"));
    }
    args.push("--".to_owned());
    args.push(spec.project_id.to_owned());
    args
}

/// Argv for `terminator-hook swarm resume`.
pub(crate) fn resume_args(data: &Path, runtime: &Path, board_id: &str) -> Vec<String> {
    vec![
        "swarm".to_owned(),
        "resume".to_owned(),
        "--data-dir".to_owned(),
        data.to_string_lossy().into_owned(),
        "--runtime-dir".to_owned(),
        runtime.to_string_lossy().into_owned(),
        board_id.to_owned(),
    ]
}

/// How the launcher knows the runner is up.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Ready {
    /// A new board: its database exists.
    BoardCreated,
    /// A resumed board: the runner holds its lock.
    RunnerLocked,
}

/// Spawns `launch` in a detached session and waits until the runner is up.
pub(crate) fn start(launch: &SwarmLaunch, data: &Path, ready: Ready) -> Result<Child, String> {
    let dir = data.join(SWARM_DIR).join(&launch.board_id);
    if matches!(ready, Ready::RunnerLocked) && terminator_core::swarm::events::runner_alive(&dir) {
        return Err(
            "The previous swarm runner is still stopping. Try again in a moment.".to_owned(),
        );
    }
    let logs = data.join(LOGS);
    std::fs::create_dir_all(&logs).map_err(|err| err.to_string())?;
    let log = logs.join(format!("{}.log", launch.board_id));
    let output = std::fs::File::create(&log).map_err(|err| err.to_string())?;
    let errors = output.try_clone().map_err(|err| err.to_string())?;
    let mut command = terminator_core::command(&launch.program);
    command
        .args(&launch.args)
        .current_dir(&launch.root)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(errors)
        .env_remove("TERMINATOR_SESSION_ID")
        .env_remove("TERMINATOR_SESSION_TOKEN");
    terminator_sys::detach_session(&mut command);
    let mut child = command.spawn().map_err(|err| err.to_string())?;
    let is_up = move || match ready {
        Ready::BoardCreated => dir.join(DB_FILE).is_file(),
        Ready::RunnerLocked => terminator_core::swarm::events::runner_alive(&dir),
    };
    // The log stays: the runner keeps writing to it, and it is the only
    // record of why a runner stopped after startup.
    if wait_for_start(&mut child, &is_up, START_WAIT)? {
        return Ok(child);
    }
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let line = text.lines().rev().find(|l| !l.trim().is_empty());
    Err(line.map_or_else(
        || "The swarm runner did not start.".to_owned(),
        |line| terminator_core::one_line(line.trim_start_matches("Error: ")),
    ))
}

fn wait_for_start(
    child: &mut Child,
    is_up: &dyn Fn() -> bool,
    limit: Duration,
) -> Result<bool, String> {
    let begin = Instant::now();
    loop {
        if is_up() {
            return Ok(true);
        }
        match child.try_wait() {
            Ok(Some(_)) => return Ok(is_up()),
            Ok(None) if begin.elapsed() < limit => {
                std::thread::sleep(POLL.min(limit.saturating_sub(begin.elapsed())));
            }
            result => {
                if is_up() {
                    return Ok(true);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(result.err().map_or_else(
                    || "Swarm startup timed out. The runner stopped.".to_owned(),
                    |err| err.to_string(),
                ));
            }
        }
    }
}
