//! Steps that run as background processes of the runner, with no terminal:
//! Claude Code without its interactive screen (`claude -p`). The runner
//! starts the process, waits for its end, and takes the agent's session
//! ID, tokens and cost from the JSON result that the agent prints itself.
//! A run that ends stops the processes that still run.
use super::{
    agent,
    progress::{Phase, Wait},
    race::{RacerEnd, RacerPhase},
    runner::{End, Runner},
};
use anyhow::{Context, Result, bail};
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use terminator_core::{
    flow::{
        Job, RacerRun, Step, StepKind, StepStatus,
        control::{self, racer_key},
        job::{JOB_ENV, JOBS},
    },
    now, quote,
    signals::{ProcSignal, signal_group},
};

/// The time a stopped process has to end before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// Most characters of a failure note that comes from the agent's output.
const MAX_NOTE: usize = 300;

/// The agent's own numbers at the end of its process, and how it ended.
type Exit = (Job, Result<(), String>);

impl Runner {
    /// Starts command step `step` as a background process in `project`.
    pub(super) fn start_job_step(
        &mut self,
        step: &Step,
        (project, port): (&terminator_core::Project, Option<u16>),
        command: &str,
    ) -> Result<Phase> {
        let StepKind::Command { cwd, .. } = &step.kind else {
            bail!("Not a command step");
        };
        let folder = cwd
            .as_ref()
            .map_or_else(|| project.path.clone(), |cwd| project.path.join(cwd));
        let prompt = self.step_prompt(step, port)?;
        let job = self.spawn_job((&step.id, None), &folder, (command, prompt.as_deref()))?;
        let moved = project.path != self.project.path;
        if let Some(run) = self.state.steps.get_mut(&step.id) {
            run.job = Some(job);
            run.started = Some(now());
            run.port = port;
            run.worktree_path = moved.then(|| project.path.clone());
        }
        // The step's own `flow` commands find it as a running step.
        self.state.set(&step.id, StepStatus::Running);
        self.changed = true;
        self.save()?;
        Ok(Phase::Command(Wait::Job))
    }

    /// Starts `command` (Claude Code) with `prompt` as a child process in
    /// `folder`. Its own `flow` commands find the step by [`JOB_ENV`].
    pub(super) fn spawn_job(
        &mut self,
        (step, racer): (&str, Option<u32>),
        folder: &Path,
        (command, prompt): (&str, Option<&str>),
    ) -> Result<Job> {
        let key = racer_key(step, racer);
        std::fs::create_dir_all(self.dir.join(JOBS))?;
        let mut line = command.to_owned();
        if let Some(prompt) = prompt {
            let prompt_file = Job::file(&self.dir, &key, "prompt");
            std::fs::write(&prompt_file, prompt)?;
            line.push_str(&format!(
                " \"$(cat {})\"",
                quote(&prompt_file.to_string_lossy())
            ));
        }
        let mut process = Command::new("sh");
        process
            .args(["-c", &line])
            .current_dir(folder)
            .env("PATH", crate::control::launch_env::path())
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(Job::file(&self.dir, &key, "json"))?)
            .stderr(std::fs::File::create(Job::file(&self.dir, &key, "err"))?)
            // The job is no terminal session: its agent's hook events must
            // not go to the runner's terminal.
            .env_remove("TERMINATOR_SESSION_ID")
            .env_remove("TERMINATOR_SESSION_TOKEN")
            .env("TERMINATOR_DATA_DIR", &self.paths.data)
            .env("TERMINATOR_RUNTIME_DIR", &self.paths.runtime)
            .env(
                JOB_ENV,
                format!(
                    "{}/{step}/{}",
                    control::run_name(&self.dir),
                    racer.unwrap_or(0)
                ),
            );
        // Its own process group: Ctrl-C in the runner's terminal does not
        // reach it, and a stop reaches the agent's child processes too.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut process, 0);
        let child = process.spawn().context("Start the agent process")?;
        let pid = child.id();
        self.jobs.insert(key, child);
        Ok(Job {
            pid,
            ..Job::default()
        })
    }

    /// Starts racer `racer` of race step `step` as a background process.
    pub(super) fn launch_job_racer(
        &mut self,
        step: &Step,
        (racer, existing): (RacerRun, &[RacerRun]),
        (folder, command, prompt): (&Path, &str, Option<&str>),
    ) -> Result<(RacerRun, RacerPhase)> {
        let index = racer.index;
        let job = self.spawn_job((&step.id, Some(index)), folder, (command, prompt))?;
        let racer = RacerRun {
            job: Some(job),
            ..racer
        };
        self.record_racer(step, existing, &racer)?;
        let phase = RacerPhase {
            index,
            wait: Wait::Job,
            started: Instant::now(),
        };
        Ok((racer, phase))
    }

    /// One poll of a step that runs as a job.
    pub(super) fn poll_job_step(&mut self, id: &str) -> End {
        let started = self.phases.get(id)?.1;
        let (usage, exit) = self.job_exit(id, started)?;
        if let Some(run) = self.state.steps.get_mut(id) {
            keep_pid(&mut run.job, usage);
            self.changed = true;
        }
        // The step's own report says more than the exit code.
        self.report_end(id).or(Some(exit))
    }

    /// One poll of a racer that runs as a job.
    pub(super) fn poll_job_racer(
        &mut self,
        id: &str,
        (index, started): (u32, Instant),
    ) -> Option<RacerEnd> {
        let (usage, exit) = self.job_exit(&racer_key(id, Some(index)), started)?;
        let racers = self.state.steps.get_mut(id).map(|run| &mut run.racers);
        if let Some(racer) = racers.and_then(|all| all.iter_mut().find(|r| r.index == index)) {
            keep_pid(&mut racer.job, usage);
            self.changed = true;
        }
        let report = agent::read_racer_report(&self.dir, id, index);
        Some(match (report, exit) {
            (Some(report), _) if report.done => RacerEnd::Done {
                note: report.note,
                outputs: report.outputs,
            },
            (Some(report), _) => RacerEnd::Failed {
                note: report
                    .note
                    .unwrap_or_else(|| "The racer reported a failure".into()),
                exited: false,
            },
            (None, Ok(())) => RacerEnd::Done {
                note: None,
                outputs: Vec::new(),
            },
            (None, Err(note)) => RacerEnd::Failed {
                note,
                exited: false,
            },
        })
    }

    /// The end of job `key`: its process ended, or it worked longer than
    /// the step time limit and was stopped. `None` while it runs.
    fn job_exit(&mut self, key: &str, started: Instant) -> Option<Exit> {
        let Some(child) = self.jobs.get_mut(key) else {
            return Some((Job::default(), Err("The agent process is gone".into())));
        };
        let status = match child.try_wait() {
            Ok(Some(status)) => status,
            Ok(None) => {
                let limit = self.step_limit.filter(|limit| started.elapsed() > *limit)?;
                self.stop_jobs(Some(key));
                let note = format!(
                    "No result in {} minutes (the step time limit). The agent process was stopped.",
                    limit.as_secs() / 60
                );
                return Some((Job::default(), Err(note)));
            }
            Err(error) => {
                self.jobs.remove(key);
                return Some((Job::default(), Err(format!("Agent process: {error}"))));
            }
        };
        self.jobs.remove(key);
        let mut job = Job::default();
        let printed = std::fs::read_to_string(Job::file(&self.dir, key, "json"));
        let result = job.take_result(&printed.unwrap_or_default());
        if let Some(result) = result.as_ref().filter(|result| !result.text.is_empty()) {
            let file = Job::file(&self.dir, key, "md");
            if std::fs::write(&file, &result.text).is_ok() {
                job.result = Some(file);
            }
        }
        let exit = match result {
            Some(result) if result.is_error => Err(short(&result.text)),
            _ if status.success() => Ok(()),
            _ => Err(self
                .error_line(key)
                .unwrap_or_else(|| format!("The agent process ended with an error ({status})"))),
        };
        Some((job, exit))
    }

    /// The last line that the job wrote to its error output.
    fn error_line(&self, key: &str) -> Option<String> {
        let text = std::fs::read_to_string(Job::file(&self.dir, key, "err")).ok()?;
        let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
        Some(short(line))
    }

    /// Stops job `key`, or every job: Ctrl-C to its process group, then a
    /// kill after [`STOP_GRACE`]. The end of a run stops its jobs, because
    /// no terminal shows them.
    pub(super) fn stop_jobs(&mut self, key: Option<&str>) {
        let keys: Vec<String> = match key {
            Some(key) => vec![key.to_owned()],
            None => self.jobs.keys().cloned().collect(),
        };
        let mut stopped: Vec<_> = keys
            .iter()
            .filter_map(|key| self.jobs.remove(key))
            .collect();
        for child in &stopped {
            let _ = signal_group(child.id(), ProcSignal::Interrupt);
        }
        let asked = Instant::now();
        while asked.elapsed() < STOP_GRACE
            && stopped
                .iter_mut()
                .any(|child| matches!(child.try_wait(), Ok(None)))
        {
            std::thread::sleep(Duration::from_millis(100));
        }
        // The leader may be gone while its children ignored Ctrl-C: the group
        // gets the kill either way. An empty group makes this a no-op.
        for child in &mut stopped {
            let _ = signal_group(child.id(), ProcSignal::Kill);
            let _ = child.wait();
        }
    }

    /// Runs pending shell objectives once after a run finishes with `Outcome::Done`.
    /// Manual objectives remain `Pending`. Never alters step or run status.
    pub(super) fn verify_shell_objectives(&mut self) {
        for index in 0..self.state.objectives.len() {
            if self.cancelled() {
                break;
            }
            let Some(obj) = self.state.objectives.get(index) else {
                continue;
            };
            if obj.manual || obj.status != terminator_core::flow::ObjectiveStatus::Pending {
                continue;
            }
            let Some(command) = obj.command.clone() else {
                continue;
            };
            let (status, note) = terminator_core::flow::objectives::run_shell_objective(
                &self.project.path,
                &command,
            );
            if let Some(obj) = self.state.objectives.get_mut(index) {
                obj.status = status;
                obj.note = note;
                obj.checked_at = Some(now());
                self.changed = true;
            }
        }
    }
}

/// The agent's numbers in the state, with the process ID that is there.
fn keep_pid(slot: &mut Option<Job>, mut usage: Job) {
    usage.pid = slot.as_ref().map_or(0, |job| job.pid);
    *slot = Some(usage);
}

/// One line of at most [`MAX_NOTE`] characters, with no control character.
fn short(text: &str) -> String {
    terminator_core::one_line(text)
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NOTE)
        .collect()
}
