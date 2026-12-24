//! Launches and polls Lead and Worker/Reviewer sessions using existing agent CLIs.
use super::super::{
    agents::{WaitFor, WaitStep, latest_mark, wait_step},
    lookup::{Ctl, NewSession},
};
use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use terminator_core::{
    AgentState, Paths, Project, State,
    flow::job::{headless_claude, prompt_command},
    quote,
    signals::{ProcSignal, signal_group},
    swarm::{BoardConfig, RuntimeInfo, Task, db, prompts, tasks, transitions},
    ui_control,
};

const STOP_GRACE: Duration = Duration::from_secs(5);
const START_LIMIT: Duration = Duration::from_mins(2);

pub(super) struct LaunchCtx<'a> {
    pub(super) paths: &'a Paths,
    pub(super) project: &'a Project,
    pub(super) config: &'a BoardConfig,
    pub(super) dir: &'a Path,
}

pub(super) struct ActiveWorker {
    pub(super) actor: String,
    pub(super) last_renew: Instant,
    kind: WorkerKind,
}

enum WorkerKind {
    Job {
        child: Child,
        out_path: std::path::PathBuf,
        /// Where this job's output starts in the appended log.
        out_start: u64,
    },
    Session {
        session_id: String,
        started: Instant,
        hook_seen: bool,
    },
}

impl ActiveWorker {
    pub(super) const fn uses_session(&self) -> bool {
        matches!(self.kind, WorkerKind::Session { .. })
    }

    pub(super) fn session_id(&self) -> Option<&str> {
        match &self.kind {
            WorkerKind::Session { session_id, .. } => Some(session_id),
            WorkerKind::Job { .. } => None,
        }
    }

    /// Returns `None` while running, `Some(Ok(note))` when done, `Some(Err(reason))` on failure.
    pub(super) fn poll(
        &mut self,
        snapshot: Option<&State>,
    ) -> Option<Result<Option<String>, String>> {
        match &mut self.kind {
            WorkerKind::Job {
                child,
                out_path,
                out_start,
            } => poll_job(child, out_path, *out_start),
            WorkerKind::Session {
                session_id,
                started,
                hook_seen,
            } => poll_session(snapshot, session_id, *started, hook_seen),
        }
    }

    pub(super) fn stop_job_if_any(&mut self) {
        if let WorkerKind::Job { child, .. } = &mut self.kind
            && child.try_wait().ok().flatten().is_none()
        {
            let _ = signal_group(child.id(), ProcSignal::Interrupt);
            let deadline = Instant::now().checked_add(STOP_GRACE);
            while child.try_wait().ok().flatten().is_none() {
                if deadline.is_some_and(|end| Instant::now() >= end) {
                    let _ = signal_group(child.id(), ProcSignal::Kill);
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn poll_job(
    child: &mut Child,
    out_path: &Path,
    out_start: u64,
) -> Option<Result<Option<String>, String>> {
    match child.try_wait() {
        Ok(None) => None,
        Ok(Some(status)) => {
            let note = read_short_output(out_path, out_start);
            if status.success() {
                Some(Ok(note))
            } else {
                Some(Err(note.unwrap_or_else(|| {
                    format!("Worker exited with status {status}")
                })))
            }
        }
        Err(err) => Some(Err(format!("Worker poll failed: {err}"))),
    }
}

fn poll_session(
    snapshot: Option<&State>,
    session_id: &str,
    started: Instant,
    hook_seen: &mut bool,
) -> Option<Result<Option<String>, String>> {
    let state = snapshot?;
    let Some(found) = state.sessions.iter().find(|s| s.id == session_id) else {
        return Some(Err(
            "Worker terminal ended without settling the task".to_owned()
        ));
    };
    if !found.lifecycle.live() {
        return Some(Err(
            "Worker terminal ended without settling the task".to_owned()
        ));
    }
    if !*hook_seen {
        if latest_mark(state, session_id).is_some() {
            *hook_seen = true;
            return None;
        }
        if started.elapsed() >= START_LIMIT {
            return Some(Err(
                "No agent hook or swarm settlement after 120 seconds".to_owned()
            ));
        }
        return None;
    }
    match wait_step(state, session_id, WaitFor::AnyStop, None) {
        Ok(WaitStep::Reached(AgentState::Completed | AgentState::WaitingInput)) => Some(Ok(None)),
        Ok(WaitStep::Reached(AgentState::Failed)) => Some(Err("Worker agent failed".to_owned())),
        Ok(WaitStep::Reached(AgentState::Stopped)) => Some(Err("Worker agent stopped".to_owned())),
        Ok(WaitStep::Ended) => Some(Err("Worker terminal ended".to_owned())),
        _ => None,
    }
}

fn read_short_output(path: &Path, start: u64) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let skip = usize::try_from(start)
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    let raw = String::from_utf8_lossy(bytes.get(skip..)?);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let last = trimmed.lines().last().unwrap_or(trimmed);
    let short: String = last.chars().take(280).collect();
    Some(short)
}

/// Starts the Lead agent in a new interactive Terminator terminal.
/// `remote` names the other computers that have workers.
pub(super) fn launch_lead(
    ctx: &LaunchCtx<'_>,
    command: &str,
    (resuming, remote): (bool, &[&str]),
) -> Result<String> {
    let ctl = Ctl::connect(ctx.paths)?;
    let session = ctl.create_session(NewSession {
        project: ctx.project,
        cwd: None,
        file: None,
    })?;
    let hook = hook_program();
    let prompt = prompts::lead_prompt(
        &hook,
        &ctx.config.id,
        &ctx.config.goal,
        ctx.config.auto_worktree,
    );
    let prompt = if remote.is_empty() {
        prompt
    } else {
        format!("{prompt}\n\n{}", prompts::remote_note(remote))
    };
    let prompt = if resuming {
        format!(
            "{prompt}\n\nThis board is resuming after a stop. Tasks may already exist: run \
             `{hook} swarm status {}` first, continue from the current state, and do not \
             recreate existing tasks.",
            ctx.config.id
        )
    } else {
        prompt
    };
    let prompt_file = write_prompt_file(ctx.dir, "lead", &prompt)?;
    let line = format!(
        "TERMINATOR_SWARM_BOARD={} TERMINATOR_SWARM_ACTOR=lead {}",
        quote(&ctx.config.id),
        prompt_command(command, &prompt_file),
    );
    send_command_and_show(ctx.paths, &session.id, &line)?;
    Ok(session.id)
}

/// Starts a Worker or Reviewer agent for `task`, optionally in its own managed worktree.
pub(super) fn launch_worker(ctx: &LaunchCtx<'_>, task: &Task, actor: &str) -> Result<ActiveWorker> {
    let ctl = Ctl::connect(ctx.paths)?;
    let (target_project, wt_name) = if ctx.config.auto_worktree {
        let name = worktree_slug(&ctx.config.id, &task.key);
        let project = ctl.step_worktree(ctx.project, &name)?;
        (project, Some(name))
    } else {
        (ctx.project.clone(), None)
    };
    let base_cmd = if task.role == "reviewer" {
        ctx.config
            .reviewer_command
            .as_deref()
            .unwrap_or(&ctx.config.worker_command)
    } else {
        &ctx.config.worker_command
    };
    let assignment = prompts::PromptTask {
        board_id: &ctx.config.id,
        task_key: &task.key,
        actor,
        brief: &task.brief,
    };
    let prompt = if task.role == "reviewer" {
        prompts::reviewer_prompt(&hook_program(), &assignment)
    } else {
        prompts::worker_prompt(&hook_program(), &assignment)
    };
    let prompt_file = write_prompt_file(ctx.dir, &format!("{}-{actor}", task.key), &prompt)?;
    let wt_path = ctx
        .config
        .auto_worktree
        .then_some(target_project.path.as_path());

    if let Some(headless) = headless_claude(base_cmd, true) {
        record_assignment(
            ctx.dir,
            &RuntimeInfo {
                task_key: &task.key,
                session_id: None,
                worktree_name: wt_name.as_deref(),
                worktree_path: wt_path,
            },
            &format!(
                "Assigned to {actor} (background job) in {}",
                target_project.path.display()
            ),
        );
        return spawn_headless_job(
            ctx,
            (&task.key, actor),
            (&target_project.path, &headless, &prompt_file),
        );
    }

    spawn_terminal_worker(
        ctx,
        (&ctl, &target_project, wt_name.as_deref(), wt_path),
        (&task.key, actor, base_cmd, &prompt_file),
    )
}

fn spawn_terminal_worker(
    ctx: &LaunchCtx<'_>,
    (ctl, target_project, wt_name, wt_path): (&Ctl, &Project, Option<&str>, Option<&Path>),
    (task_key, actor, base_cmd, prompt_file): (&str, &str, &str, &Path),
) -> Result<ActiveWorker> {
    let session = ctl.create_session(NewSession {
        project: target_project,
        cwd: None,
        file: None,
    })?;
    record_assignment(
        ctx.dir,
        &RuntimeInfo {
            task_key,
            session_id: Some(&session.id),
            worktree_name: wt_name,
            worktree_path: wt_path,
        },
        &format!(
            "Assigned to {actor} in {} (session {})",
            target_project.path.display(),
            session.id
        ),
    );
    let line = format!(
        "TERMINATOR_SWARM_BOARD={} TERMINATOR_SWARM_TASK={} TERMINATOR_SWARM_ACTOR={} {}",
        quote(&ctx.config.id),
        quote(task_key),
        quote(actor),
        prompt_command(base_cmd, prompt_file),
    );
    send_command_and_show(ctx.paths, &session.id, &line)?;
    Ok(ActiveWorker {
        actor: actor.to_owned(),
        last_renew: Instant::now(),
        kind: WorkerKind::Session {
            session_id: session.id,
            started: Instant::now(),
            hook_seen: false,
        },
    })
}

fn record_assignment(dir: &Path, info: &RuntimeInfo<'_>, note: &str) {
    if let Ok(mut conn) = db::open_db(dir) {
        let _ = tasks::attach_runtime(&conn, info);
        let _ = transitions::post_message(&mut conn, info.task_key, "system", note);
    }
}

fn spawn_headless_job(
    ctx: &LaunchCtx<'_>,
    (task_key, actor): (&str, &str),
    (cwd, command, prompt_file): (&Path, &str, &Path),
) -> Result<ActiveWorker> {
    let jobs_dir = ctx.dir.join("jobs");
    std::fs::create_dir_all(&jobs_dir)?;
    let out_path = jobs_dir.join(format!("{task_key}-{actor}.out"));
    let err_path = jobs_dir.join(format!("{task_key}-{actor}.err"));
    let line = prompt_command(command, prompt_file);
    let out = append(&out_path)?;
    let out_start = out.metadata().map_or(0, |m| m.len());
    let mut proc = Command::new("sh");
    proc.args(["-c", &line])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(append(&err_path)?)
        .env_remove("TERMINATOR_SESSION_ID")
        .env_remove("TERMINATOR_SESSION_TOKEN")
        .env("TERMINATOR_DATA_DIR", &ctx.paths.data)
        .env("TERMINATOR_RUNTIME_DIR", &ctx.paths.runtime)
        .env("TERMINATOR_SWARM_BOARD", &ctx.config.id)
        .env("TERMINATOR_SWARM_TASK", task_key)
        .env("TERMINATOR_SWARM_ACTOR", actor);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut proc, 0);
    let child = proc.spawn().context("Start headless swarm worker")?;
    Ok(ActiveWorker {
        actor: actor.to_owned(),
        last_renew: Instant::now(),
        kind: WorkerKind::Job {
            child,
            out_path,
            out_start,
        },
    })
}

/// Opens a job log for appending, so a reused name never loses old output.
fn append(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// This runner's own `terminator-hook`, shell-quoted. Agent terminals do not
/// have it on `PATH`, so prompts name it by absolute path.
fn hook_program() -> String {
    std::env::current_exe().map_or_else(
        |_| "terminator-hook".to_owned(),
        |exe| quote(&exe.to_string_lossy()),
    )
}

fn write_prompt_file(dir: &Path, stem: &str, text: &str) -> Result<std::path::PathBuf> {
    let prompts_dir = dir.join("prompts");
    std::fs::create_dir_all(&prompts_dir)?;
    let path = prompts_dir.join(format!("{stem}.txt"));
    std::fs::write(&path, text)?;
    Ok(path)
}

fn worktree_slug(board_id: &str, task_key: &str) -> String {
    const MAX_BOARD: usize = 18;
    const MAX_TASK: usize = 32;
    let short_board: String = board_id.chars().take(MAX_BOARD).collect();
    let short_task: String = task_key.chars().take(MAX_TASK).collect();
    if board_id.chars().count() > MAX_BOARD || task_key.chars().count() > MAX_TASK {
        let suffix = fnv1a_32_hex(board_id, task_key);
        format!("swarm-{short_board}-{short_task}-{suffix}")
    } else {
        format!("swarm-{short_board}-{short_task}")
    }
}

fn fnv1a_32_hex(board_id: &str, task_key: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in board_id
        .as_bytes()
        .iter()
        .chain(std::iter::once(&0u8))
        .chain(task_key.as_bytes())
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let folded = u32::try_from((hash ^ (hash >> 32)) & 0xffff_ffff).unwrap_or(0);
    format!("{folded:08x}")
}

fn send_command_and_show(paths: &Paths, session_id: &str, line: &str) -> Result<()> {
    Ctl::connect(paths)?.type_and_enter(session_id, line.as_bytes().to_vec())?;
    let _ = ui_control::rpc(
        paths,
        ui_control::Request::ShowSession {
            session: session_id.to_owned(),
            anchor: None,
            split: None,
            background: true,
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::worktree_slug;

    #[test]
    fn long_task_keys_with_same_prefix_get_distinct_slugs() {
        let prefix = "a".repeat(32);
        let key_a = format!("{prefix}-alpha01");
        let key_b = format!("{prefix}-bravo02");
        assert_eq!(key_a.len(), 40);
        assert_eq!(key_b.len(), 40);
        let slug_a = worktree_slug("board-1", &key_a);
        let slug_b = worktree_slug("board-1", &key_b);
        assert_ne!(slug_a, slug_b);
        assert_eq!(slug_a, worktree_slug("board-1", &key_a));
        assert_eq!(worktree_slug("board-1", "short"), "swarm-board-1-short");
    }
}
