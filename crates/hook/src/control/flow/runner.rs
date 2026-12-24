//! The run loop of `terminator-hook flow run`. It starts each step when
//! the steps it needs are done, and it records the run in the state file.
//! It never closes or restarts a session.
use super::{
    super::lookup::{Ctl, NewSession},
    ANSWERS, CANCEL,
    cancel::Cancelled,
    progress::{ENDED, Phase, Progress, Wait, progress},
    retry::take_retries,
};
use crate::output::Output;
use anyhow::{Result, bail};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use terminator_core::{
    flow::{
        Flow, Outcome, RunState, STATE_FILE, Step, StepKind, StepRun, StepStatus, control,
        worktree_port,
    },
    *,
};

const POLL: Duration = Duration::from_millis(500);
/// Longest wait for the agent's first hook report.
pub(super) const START_LIMIT: Duration = Duration::from_mins(2);
pub(super) const WAITS_FOR_HOOK: &str =
    "Waiting for an agent hook or a flow report. Shell commands must send a flow report.";

/// How a running step ended, or `None` while it runs.
pub(super) type End = Option<Result<(), String>>;

pub(super) struct Runner {
    pub(super) machines: super::machines::Machines,
    pub(super) paths: Paths,
    pub(super) project: Project,
    pub(super) flow: Flow,
    /// The run folder.
    pub(super) dir: PathBuf,
    pub(super) state: RunState,
    /// Running steps, with the time the phase started.
    pub(super) phases: BTreeMap<String, (Phase, Instant)>,
    /// The last state file text.
    saved: Vec<u8>,
    /// The state changed after the last save.
    pub(super) changed: bool,
    /// Ctrl-C, SIGTERM or SIGHUP (its terminal closed): cancel the run.
    interrupted: Arc<AtomicBool>,
    /// After a failure, wait for Retry or Cancel instead of ending.
    hold: bool,
    /// The most agents that run at one time (`--max-parallel`, then
    /// `flow limit`). A gate takes no slot.
    pub(super) limit: u32,
    /// The longest time an agent can work on one step (`--step-timeout`).
    pub(super) step_limit: Option<Duration>,
    /// The background processes of the steps that have no terminal.
    pub(super) jobs: BTreeMap<String, std::process::Child>,
}

/// The flag that SIGINT, SIGTERM and SIGHUP set. Register it before the run
/// folder exists: a signal that comes before the first state file write
/// then still ends the run as cancelled, so no empty run folder stays.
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

impl Runner {
    /// The runner of flow file `file` (`flow` is its content) in the new
    /// run folder `dir`. `interrupted` is the [`interrupt_flag`].
    pub(super) fn new(
        paths: Paths,
        project: Project,
        (flow, file): (Flow, &str),
        (dir, interrupted): (PathBuf, Arc<AtomicBool>),
    ) -> Self {
        let mut state = RunState::new(&flow, file, &project.id);
        state.max_parallel = control::DEFAULT_PARALLEL;
        Self {
            state,
            limit: control::DEFAULT_PARALLEL,
            step_limit: None,
            jobs: BTreeMap::new(),
            machines: super::machines::Machines::default(),
            paths,
            project,
            flow,
            dir,
            phases: BTreeMap::new(),
            saved: Vec::new(),
            changed: true,
            interrupted,
            hold: true,
        }
    }

    /// The run's input values, for its state file (the flow has them in
    /// its texts already), and whether it waits for Retry after a failure.
    pub(super) fn with_inputs(
        mut self,
        values: std::collections::BTreeMap<String, String>,
        hold: bool,
    ) -> Self {
        self.state.inputs = values;
        self.hold = hold;
        self
    }

    /// Runs until every step is done, a step stops the run, or the user
    /// cancels. A cancel starts no new step and leaves sessions alone.
    /// The run ends (`ended`) also when the loop fails; a runner that dies
    /// without a write lets its lock go, so readers see it gone.
    pub(super) fn run(mut self) -> Result<Outcome> {
        std::fs::create_dir_all(self.dir.join(ANSWERS))?;
        // Before the first state file write: a reader never sees this run
        // without its runner's lock.
        let _lock = control::hold_runner(&self.dir)?;
        terminator_core::flow::report::append_event(
            &self.dir,
            "run_started",
            None,
            Some(&self.flow.name),
        );
        let looped = self.run_loop();
        // No terminal shows a background process: none stays after its run.
        self.stop_jobs(None);
        if let Err(error) = &looped {
            self.state
                .abort(&format!("The flow runner stopped: {error:#}"));
        }
        self.state.ended = true;
        let outcome = self.flow.outcome(&self.state);
        if outcome == Outcome::Done {
            self.verify_shell_objectives();
        }
        self.changed = true;
        let saved = self.save();
        terminator_core::flow::report::append_event(
            &self.dir,
            "run_ended",
            None,
            Some(match outcome {
                Outcome::Done => "done",
                Outcome::Active | Outcome::Stopped => "stopped",
            }),
        );
        looped?;
        saved?;
        Ok(outcome)
    }

    fn run_loop(&mut self) -> Result<()> {
        self.preflight()?;
        loop {
            if self.cancelled() {
                self.state.cancel();
                self.changed = true;
                break;
            }
            self.retries();
            self.ingest_proposals();
            self.skips();
            self.start_ready();
            self.poll_running();
            self.ingest_proposals();
            self.skips();
            self.sync_questions();
            self.save()?;
            // The run is active while a step runs or can start, and, with
            // `hold`, while a failed step can be retried.
            let running = self
                .state
                .steps
                .values()
                .any(|run| run.status == StepStatus::Running);
            let held = self.hold && self.state.steps.values().any(StepRun::retryable);
            if self.ready().is_empty() && !running && !held {
                break;
            }
            std::thread::sleep(POLL);
        }
        Ok(())
    }

    /// Takes the Retry requests: each retried step waits again and starts
    /// with the other steps that can start.
    pub(super) fn retries(&mut self) {
        for id in take_retries(&self.dir, &mut self.state) {
            self.phases.remove(&id);
            self.changed = true;
            let attempt = self.state.steps.get(&id).map_or(1, StepRun::attempt);
            Output::line_or_drop(format_args!("{id}: retry, attempt {attempt}"));
        }
    }

    /// Writes the state file when the state changed.
    pub(super) fn save(&mut self) -> Result<()> {
        if !self.changed {
            return Ok(());
        }
        let text = serde_json::to_vec_pretty(&self.state)?;
        if text != self.saved {
            atomic_write(&self.dir.join(STATE_FILE), &text)?;
            self.saved = text;
        }
        self.changed = false;
        Ok(())
    }

    /// Cancel or a signal (SIGINT, SIGTERM, SIGHUP) came: no step starts.
    pub(super) fn cancelled(&self) -> bool {
        self.interrupted.load(Ordering::Relaxed) || self.dir.join(CANCEL).exists()
    }

    pub(super) fn ready(&self) -> Vec<Step> {
        self.flow.ready(&self.state).into_iter().cloned().collect()
    }

    pub(super) fn start(&mut self, step: &Step) {
        if let Some(target) = self.machines.assignments.targets.get(&step.id).cloned() {
            let started = self.start_remote(step, target);
            self.started(step, started);
            return;
        }
        let started = match &step.kind {
            StepKind::Gate {
                message,
                options,
                pick,
            } => {
                self.announce_gate(step, (message, options, pick.as_deref()));
                Ok(Phase::Gate)
            }
            StepKind::Command {
                race: Some(race), ..
            } => self.start_race(step, race),
            StepKind::Command { .. } => self.start_command(step),
        };
        self.started(step, started);
    }

    /// Records the result of a launch. A launch that Cancel stopped leaves
    /// its step waiting: the run's cancel marks it cancelled, not failed.
    pub(super) fn started(&mut self, step: &Step, started: Result<Phase>) {
        match started {
            Err(error) if error.is::<Cancelled>() => {}
            Ok(phase) => {
                self.state.set(&step.id, StepStatus::Running);
                if let Some(run) = self.state.steps.get_mut(&step.id) {
                    run.started.get_or_insert_with(now);
                }
                self.changed = true;
                self.phases.insert(step.id.clone(), (phase, Instant::now()));
                terminator_core::flow::report::append_event(
                    &self.dir,
                    if matches!(step.kind, StepKind::Gate { .. }) {
                        "gate_waiting"
                    } else {
                        "step_started"
                    },
                    Some(&step.id),
                    None,
                );
                Output::line_or_drop(format_args!("{}: started", step.id));
            }
            Err(error) => self.finish(&step.id, Some(Err(format!("{error:#}")))),
        }
    }

    /// A new terminal with the command typed and Enter pressed: the Run
    /// of the flow is the user's consent for that Enter.
    fn start_command(&mut self, step: &Step) -> Result<Phase> {
        let StepKind::Command {
            command,
            prompt,
            cwd,
            worktree,
            ..
        } = &step.kind
        else {
            bail!("Not a command step");
        };
        let ctl = Ctl::connect(&self.paths)?;
        let mut project = self.project.clone();
        let mut port = None;
        if let Some(name) = worktree {
            project = ctl.step_worktree(&project, name)?;
            port = Some(worktree_port(&self.project.path, name));
        } else if let Some(picked) = self.picked_worktree_for(step) {
            // The winner's worktree is a project of its own: the daemon
            // starts the terminal in the folder of the project it gets.
            let mut known = ctl.state.projects.iter();
            let found = known.find(|known| known.path == picked.path).cloned();
            project = found.unwrap_or(picked);
        }
        // The worktree can take seconds: Cancel during it starts no
        // terminal.
        if self.cancelled() {
            return Err(Cancelled.into());
        }
        let command = terminator_core::flow::race::fill_runtime(command, None, port, true)
            .map_err(|e| anyhow::anyhow!(e))?;
        // Claude Code with a prompt needs no terminal: it runs as a
        // background process of this runner.
        if let Some(command) = super::wait::headless_claude(&command, prompt.is_some()) {
            return self.start_job_step(step, (&project, port), &command);
        }
        let session = ctl.create_session(NewSession {
            project: &project,
            cwd: cwd.as_ref().map(|cwd| project.path.join(cwd)),
            file: None,
        })?;
        // The step's own commands (`flow context`, `flow report`, `flow
        // ask`) find their run by this session. The state file must have
        // it before the command can run.
        if let Some(run) = self.state.steps.get_mut(&step.id) {
            run.session = Some(session.id.clone());
            run.started = Some(now());
            run.port = port;
            if worktree.is_some() || project.path != self.project.path {
                run.worktree_path = Some(project.path.clone());
            }
        }
        self.state.set(&step.id, StepStatus::Running);
        self.changed = true;
        self.save()?;
        // The prompt goes in the command: the agent starts with it and
        // the terminal stays interactive.
        let line = match self.step_prompt(step, port)? {
            Some(text) => self.with_prompt(&command, &step.id, &text)?,
            None => command,
        };
        self.send_and_show(&session.id, &line)?;
        self.set_waits(&step.id, Some(WAITS_FOR_HOOK));
        Ok(Phase::Command(Wait::Starting {
            prompted: prompt.is_some(),
        }))
    }

    /// The prompt of a command step, with the flow rules and the results
    /// of the steps it needs.
    pub(super) fn step_prompt(&self, step: &Step, port: Option<u16>) -> Result<Option<String>> {
        let StepKind::Command {
            prompt: Some(prompt),
            ..
        } = &step.kind
        else {
            return Ok(None);
        };
        let text = self.handoff_prompt(step, prompt);
        let text = terminator_core::flow::race::fill_runtime(&text, None, port, false)
            .map_err(|e| anyhow::anyhow!(e))?;
        Ok(Some(text))
    }

    /// What the step waits for, in the state file: the Flows views show it.
    fn set_waits(&mut self, id: &str, text: Option<&str>) {
        if let Some(run) = self.state.steps.get_mut(id) {
            run.waits_for = text.map(str::to_owned);
            self.changed = true;
        }
        // A failed write only loses this display text.
        let _ = self.save();
    }

    /// Polls each running step. Only the hook state of a command step needs
    /// the daemon's snapshot; a gate's answer and a step's own report are
    /// files, read also when the daemon does not answer.
    pub(super) fn poll_running(&mut self) {
        let commands = self
            .phases
            .values()
            .any(|(phase, _)| matches!(phase, Phase::Command(_) | Phase::Race(_)));
        // A daemon that does not answer now can answer later.
        let snapshot = commands.then(|| Ctl::snapshot(&self.paths).ok()).flatten();
        let running: Vec<String> = self.phases.keys().cloned().collect();
        for id in running {
            let end = self.poll(&id, snapshot.as_ref());
            self.finish(&id, end);
        }
    }

    fn poll(&mut self, id: &str, snapshot: Option<&State>) -> End {
        match &self.phases.get(id)?.0 {
            Phase::Gate => return self.gate_answer(id),
            Phase::Remote => return self.poll_remote(id),
            Phase::Race(_) => return self.poll_race(id, snapshot),
            Phase::Command(Wait::Job) => return self.poll_job_step(id),
            Phase::Command(_) => {}
        }
        // The step's own report (`flow report`) is explicit, so it comes
        // before the hook state and before an ended terminal. It needs no
        // snapshot.
        if let Some(end) = self.report_end(id) {
            return Some(end);
        }
        self.poll_command(id, snapshot)
    }

    /// Terminal deadlines apply even if the daemon misses a snapshot.
    /// A promptless shell script can use --step-timeout for a longer task.
    pub(super) fn pending_error(&self, wait: &Wait, since: Instant) -> Option<String> {
        match wait {
            Wait::Starting { prompted } if *prompted || self.step_limit.is_none() => {
                (since.elapsed() >= START_LIMIT).then(||
                    "No agent hook or flow report in 120 seconds. Install the agent hooks or use terminator-hook flow report.".to_owned())
            }
            Wait::Starting { .. } | Wait::Working { .. } => self.overdue(since),
            Wait::Job => None,
        }
    }

    fn poll_command(&mut self, id: &str, snapshot: Option<&State>) -> End {
        let session = self.session_of(id);
        let (Phase::Command(wait), started) = self.phases.get(id)? else {
            return None;
        };
        match snapshot.map_or(Progress::Pending, |state| progress(state, &session, wait)) {
            Progress::Done => Some(Ok(())),
            Progress::Failed(note) => {
                // The terminal ended with no report: the stall badge says so.
                if note == ENDED
                    && let Some(run) = self.state.steps.get_mut(id)
                {
                    run.exited = true;
                }
                Some(Err(note.to_owned()))
            }
            Progress::Started => {
                // The prompt was in the command, so a stop state that is
                // there now is already the end of the agent's work.
                let working = Phase::Command(Wait::Working { since: None });
                self.phases.insert(id.to_owned(), (working, Instant::now()));
                self.set_waits(id, None);
                None
            }
            Progress::Pending => self.pending_error(wait, *started).map(Err),
        }
    }

    fn finish(&mut self, id: &str, end: End) {
        match end {
            None => return,
            Some(Ok(())) => {
                self.state.set(id, StepStatus::Done);
                let choice = self.state.steps.get(id).and_then(|run| run.choice.clone());
                terminator_core::flow::report::append_event(
                    &self.dir,
                    "step_done",
                    Some(id),
                    choice.as_deref(),
                );
                match choice {
                    Some(option) => Output::line_or_drop(format_args!("{id}: done: {option}")),
                    None => Output::line_or_drop(format_args!("{id}: done")),
                }
                self.loop_back(id);
            }
            Some(Err(note)) => {
                terminator_core::flow::report::append_event(
                    &self.dir,
                    "step_failed",
                    Some(id),
                    Some(&note),
                );
                Output::line_or_drop(format_args!("{id}: failed: {note}"));
                self.state.fail(id, note);
            }
        }
        self.changed = true;
        self.phases.remove(id);
        if let Some(run) = self.state.steps.get_mut(id) {
            run.waits_for = None;
            if run.status != StepStatus::Waiting {
                run.finished = Some(now());
            }
        }
    }
}
