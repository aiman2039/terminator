//! Cancel during launches: a launch can take seconds (a worktree, a new
//! terminal), so the runner checks Cancel and the signals before each step
//! it starts, and again after a step's worktree setup. A launch that Cancel
//! stopped starts no terminal; its step stays waiting until the run's
//! cancel marks it cancelled.
//!
//! The parallel limit is here too: a step that can start waits while the
//! agents that run fill the limit.
use super::{progress::Phase, runner::Runner};
use std::time::{Duration, Instant};
use terminator_core::flow::{Step, StepKind, control};

#[cfg(test)]
impl Runner {
    /// Command step `id` runs in `session`, past its prompt.
    pub(super) fn running_command(&mut self, id: &str, session: &str) {
        use terminator_core::flow::StepStatus;
        self.state.set(id, StepStatus::Running);
        if let Some(run) = self.state.steps.get_mut(id) {
            run.session = Some(session.to_owned());
        }
        let phase = Phase::Command(super::progress::Wait::Working { since: None });
        self.phases.insert(id.to_owned(), (phase, Instant::now()));
    }

    /// Gate step `id` waits for its answer.
    pub(super) fn running_gate(&mut self, id: &str) {
        self.state
            .set(id, terminator_core::flow::StepStatus::Running);
        self.phases
            .insert(id.to_owned(), (Phase::Gate, Instant::now()));
    }

    pub(super) fn state(&self) -> &terminator_core::flow::RunState {
        &self.state
    }
}

/// A launch that Cancel or a signal stopped before its terminal existed.
#[derive(Debug)]
pub(super) struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The run was cancelled before this step started")
    }
}

impl std::error::Error for Cancelled {}

/// The agents that `step` starts: 0 for a gate, one for each racer.
fn slots_of(step: &Step) -> usize {
    match &step.kind {
        StepKind::Gate { .. } => 0,
        StepKind::Command {
            race: Some(race), ..
        } => race.len(),
        StepKind::Command { .. } => 1,
    }
}

impl Runner {
    /// The run's limits: the most agents at one time, and the longest
    /// working time of one step (none: no time limit).
    pub(super) fn with_limits(mut self, parallel: u32, step_limit: Option<Duration>) -> Self {
        self.limit = parallel.clamp(1, control::MAX_PARALLEL);
        self.state.max_parallel = self.limit;
        self.step_limit = step_limit;
        self
    }

    /// The failure note of a step whose agent worked since `since` for
    /// longer than the step time limit. The terminal stays.
    pub(super) fn overdue(&self, since: Instant) -> Option<String> {
        let limit = self.step_limit.filter(|limit| since.elapsed() > *limit)?;
        Some(format!(
            "No result in {} minutes (the step time limit). The terminal stays; Retry starts a new one.",
            limit.as_secs() / 60
        ))
    }

    /// Starts each step that can start while the parallel limit has room,
    /// in file order, and stops at the first Cancel. A step with no room
    /// waits; a later step that fits can start before it.
    pub(super) fn start_ready(&mut self) {
        self.read_limit();
        for step in self.ready() {
            if self.cancelled() {
                return;
            }
            let needs = slots_of(&step);
            if needs > 0 && !self.has_room(needs) {
                let text = format!("Waits for a free slot (limit {})", self.limit);
                self.note_wait(&step.id, Some(text));
                continue;
            }
            self.note_wait(&step.id, None);
            self.start(&step);
        }
    }

    /// The limit that `flow limit` set, when it changed.
    fn read_limit(&mut self) {
        if let Some(limit) = control::read_limit(&self.dir).filter(|limit| *limit != self.limit) {
            self.limit = limit;
            self.state.max_parallel = limit;
            self.changed = true;
        }
    }

    /// The agents that run now: one for a command step, the active racers
    /// of a race step. A gate has none.
    pub(super) fn busy(&self) -> usize {
        let agents = self.phases.values().map(|(phase, _)| match phase {
            Phase::Command(_) | Phase::Remote => 1,
            Phase::Race(racers) => racers.len(),
            Phase::Gate => 0,
        });
        agents.sum()
    }

    /// `needs` more agents fit in the limit. A step that needs more than
    /// the limit (a race) starts when no agent runs, so it cannot wait
    /// for ever.
    fn has_room(&self, needs: usize) -> bool {
        let busy = self.busy();
        busy == 0 || busy.saturating_add(needs) <= self.limit as usize
    }

    /// What a step that did not start waits for. Display only.
    fn note_wait(&mut self, id: &str, text: Option<String>) {
        if let Some(run) = self
            .state
            .steps
            .get_mut(id)
            .filter(|run| run.waits_for != text)
        {
            run.waits_for = text;
            self.changed = true;
        }
    }
}
