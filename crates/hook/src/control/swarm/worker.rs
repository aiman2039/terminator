//! Launches and polls Lead and Worker/Reviewer sessions using existing agent CLIs.
use super::super::{
    agents::{WaitFor, WaitStep, latest_mark, wait_step},
    launch_env,
    lookup::{Ctl, NewSession},
};
use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use terminator_core::{
    AgentState, Paths, Project, Request, State,
    flow::Job,
    flow::job::{headless_claude, prompt_command},
    one_line, quote, rpc,
    signals::{ProcSignal, signal_group},
    swarm::{BoardConfig, RuntimeInfo, Task, db, prompts, tasks, transitions, worktree},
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
        out: JobLog,
        err: JobLog,
    },
    Session {
        session_id: String,
        started: Instant,
        hook_seen: bool,
    },
}

/// One appended log of a background job, and where this job's part starts.
struct JobLog {
    path: std::path::PathBuf,
    start: u64,
}

impl JobLog {
    /// Opens `path` for appending, so a reused name never loses old output.
    fn open(path: std::path::PathBuf) -> std::io::Result<(Self, std::fs::File)> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        let start = file.metadata().map_or(0, |m| m.len());
        Ok((Self { path, start }, file))
    }

    /// The agent's own answer in its JSON result, else the last line.
    fn note(&self) -> Option<String> {
        const MAX_NOTE: usize = 280;
        let bytes = std::fs::read(&self.path).ok()?;
        let skip = usize::try_from(self.start).unwrap_or(usize::MAX);
        let raw = String::from_utf8_lossy(bytes.get(skip..)?).into_owned();
        let last = raw.trim().lines().last()?;
        let text = Job::default()
            .take_result(last)
            .map(|result| result.text)
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| last.to_owned());
        Some(one_line(&text).chars().take(MAX_NOTE).collect())
    }
}

impl ActiveWorker {
    pub(super) const fn uses_session(&self) -> bool {
        matches!(self.kind, WorkerKind::Session { .. })
    }

    /// Returns `None` while running, `Some(Ok(note))` when done, `Some(Err(reason))` on failure.
    pub(super) fn poll(
        &mut self,
        snapshot: Option<&State>,
    ) -> Option<Result<Option<String>, String>> {
        match &mut self.kind {
            WorkerKind::Job { child, out, err } => poll_job(child, (out, err)),
            WorkerKind::Session {
                session_id,
                started,
                hook_seen,
            } => poll_session(snapshot, session_id, *started, hook_seen),
        }
    }

    /// Stops this worker during runner shutdown: a background job gets SIGINT
    /// and then SIGKILL, and a terminal session is stopped.
    pub(super) fn stop(&mut self, paths: &Paths) {
        if let WorkerKind::Session { session_id, .. } = &self.kind {
            let _ = rpc(
                paths,
                Request::Stop {
                    session: session_id.clone(),
                },
            );
            return;
        }
        self.stop_job_if_any();
    }

    /// Stops a paused worker. Returns false when a terminal Stop failed and
    /// the session still looks live, so the runner keeps the record and retries
    /// on the next poll instead of starting a second worker on the same task.
    pub(super) fn stop_for_pause(&mut self, paths: &Paths) -> bool {
        let WorkerKind::Session { session_id, .. } = &self.kind else {
            self.stop_job_if_any();
            return true;
        };
        let sid = session_id.clone();
        if rpc(
            paths,
            Request::Stop {
                session: sid.clone(),
            },
        )
        .is_ok()
        {
            return true;
        }
        Ctl::snapshot(paths).is_ok_and(|state| {
            state
                .sessions
                .iter()
                .find(|session| session.id == sid)
                .is_none_or(|session| !session.lifecycle.live())
        })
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
    (out, err): (&JobLog, &JobLog),
) -> Option<Result<Option<String>, String>> {
    match child.try_wait() {
        Ok(None) => None,
        Ok(Some(status)) => {
            if status.success() {
                Some(Ok(out.note()))
            } else {
                // A shell error such as "command not found" is only here.
                let reason = out.note().or_else(|| err.note());
                Some(Err(reason.map_or_else(
                    || format!("Worker ended with {status}"),
                    |reason| format!("{reason} ({status})"),
                )))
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
        prompt_command(&launch_env::own_server(command), &prompt_file),
    );
    send_command_and_show(ctx.paths, &session.id, &line)?;
    Ok(session.id)
}

/// Starts a Worker or Reviewer agent for `task`, optionally in its own managed worktree.
pub(super) fn launch_worker(ctx: &LaunchCtx<'_>, task: &Task, actor: &str) -> Result<ActiveWorker> {
    let ctl = Ctl::connect(ctx.paths)?;
    let (target_project, wt_name) = if ctx.config.auto_worktree {
        let name = worktree::worktree_name(&ctx.config.id, &task.key);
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
        prompt_command(&launch_env::own_server(base_cmd), prompt_file),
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
    let line = prompt_command(command, prompt_file);
    let (out, out_file) = JobLog::open(jobs_dir.join(format!("{task_key}-{actor}.out")))?;
    let (err, err_file) = JobLog::open(jobs_dir.join(format!("{task_key}-{actor}.err")))?;
    let mut proc = Command::new("sh");
    proc.args(["-c", &line])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(out_file)
        .stderr(err_file)
        .env("PATH", launch_env::path())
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
        kind: WorkerKind::Job { child, out, err },
    })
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
    use super::JobLog;

    fn note(text: &str) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("job.out");
        std::fs::write(&path, "an earlier worker\n").unwrap();
        let (log, _file) = JobLog::open(path.clone()).unwrap();
        let old = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{old}{text}")).unwrap();
        log.note()
    }

    #[test]
    fn a_job_note_is_the_reason_and_never_raw_json_or_older_output() {
        assert_eq!(note(""), None);
        assert_eq!(
            note("sh: claude: command not found\n").as_deref(),
            Some("sh: claude: command not found")
        );
        assert_eq!(
            note(r#"{"type":"result","is_error":true,"result":"Not logged in"}"#).as_deref(),
            Some("Not logged in")
        );
    }
}
