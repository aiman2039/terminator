//! The lanes of the Agent track page: one lane for each agent terminal of
//! a live run, with its place on the track of the flow's steps. Display
//! data only, from the run state file: nothing here starts a step, types
//! into a terminal or changes a run.
use super::Run;
use terminator_core::flow::{Job, RacerRun, StepRun, StepStatus};

/// One agent terminal of a run: a command step, or one racer of a race.
pub(super) struct Lane<'a> {
    pub(super) step: &'a String,
    pub(super) state: &'a StepRun,
    pub(super) racer: Option<&'a RacerRun>,
    /// The gate after this step that waits for the user.
    pub(super) gate: Option<(&'a String, &'a StepRun)>,
    /// The steps that start after this one, in flow order.
    pub(super) pit: Vec<&'a String>,
    /// The agent's place on the track: 0 is the start, 1 the finish.
    pub(super) place: f32,
}

impl Lane<'_> {
    /// The status of this lane's agent: its racer's, else its step's.
    pub(super) fn status(&self) -> StepStatus {
        self.racer.map_or(self.state.status, |racer| racer.status)
    }

    /// The terminal session of this lane's agent.
    pub(super) fn session(&self) -> Option<&String> {
        match self.racer {
            Some(racer) => racer.session.as_ref(),
            None => self.state.session.as_ref(),
        }
    }

    /// The background process of this lane's agent, when it has no terminal.
    pub(super) fn job(&self) -> Option<&Job> {
        match self.racer {
            Some(racer) => racer.job.as_ref(),
            None => self.state.job.as_ref(),
        }
    }

    /// The step's open question is this lane's: a race step shows the
    /// question of one racer.
    pub(super) fn asks(&self) -> bool {
        let racer = self.racer.map(|racer| racer.index);
        self.state.question.is_some() && (racer.is_none() || racer == self.state.question_racer)
    }
}

/// What the Agent track page shows of one live run.
pub(super) struct Board<'a> {
    pub(super) lanes: Vec<Lane<'a>>,
    /// Gates that wait and have no lane: no step before them has a terminal.
    pub(super) gates: Vec<(&'a String, &'a StepRun)>,
    /// Steps that can start and wait for a free slot.
    pub(super) pit: Vec<&'a String>,
    /// The names of the track's parts: the pit, each step, the finish.
    pub(super) parts: Vec<&'a str>,
    /// The agents that run now.
    pub(super) busy: usize,
}

fn is_gate_that_waits(step: &StepRun) -> bool {
    step.gate.is_some() && step.status == StepStatus::Running
}

/// The steps that need `id`, in flow order.
fn after<'a>(run: &'a Run, id: &str) -> impl Iterator<Item = (&'a String, &'a StepRun)> {
    let steps = run.state.order.iter();
    steps
        .filter_map(|other| Some((other, run.state.steps.get(other)?)))
        .filter(move |(_, step)| step.needs.iter().any(|needs| needs == id))
}

/// A command step has a lane while its agent works, after it failed, and
/// after it is done until a step after it starts (a gate that waits is
/// not a start).
fn has_lane(run: &Run, id: &str, step: &StepRun) -> bool {
    if step.gate.is_some() {
        return false;
    }
    match step.status {
        StepStatus::Running | StepStatus::Failed => true,
        StepStatus::Done
            if step.session.is_some() || step.job.is_some() || !step.racers.is_empty() =>
        {
            after(run, id)
                .all(|(_, next)| next.status == StepStatus::Waiting || is_gate_that_waits(next))
        }
        _ => false,
    }
}

/// The place of step number `index` (0 is the first) on a track of
/// `parts` parts, by its status.
fn place_of(index: usize, parts: usize, status: StepStatus, to_gate: Option<usize>) -> f32 {
    let part = match (status, to_gate) {
        // Done, and a gate after it waits: at the start of the gate's part.
        (StepStatus::Done, Some(gate)) => gate as f32 + 1.1,
        // Done with no step after it: in the finish part.
        (StepStatus::Done, None) => parts as f32 - 0.5,
        (StepStatus::Failed, _) => index as f32 + 1.3,
        _ => index as f32 + 1.5,
    };
    (part / parts as f32).clamp(0.0, 1.0)
}

/// The lanes, the gates with no lane and the shared pit of a live run.
pub(super) fn board<'a>(run: &'a Run) -> Board<'a> {
    let order = &run.state.order;
    let index_of = |id: &str| order.iter().position(|other| other == id);
    let mut parts = vec!["Pit"];
    parts.extend(order.iter().map(String::as_str));
    parts.push("Finish");
    let mut board = Board {
        lanes: Vec::new(),
        gates: Vec::new(),
        pit: Vec::new(),
        busy: 0,
        parts,
    };
    let count = board.parts.len();
    for (index, id) in order.iter().enumerate() {
        let Some(step) = run
            .state
            .steps
            .get(id)
            .filter(|step| has_lane(run, id, step))
        else {
            continue;
        };
        let gate = after(run, id).find(|(_, next)| is_gate_that_waits(next));
        let to_gate = gate.and_then(|(gate, _)| index_of(gate));
        let pit: Vec<&String> = after(run, id)
            .filter(|(_, next)| next.status == StepStatus::Waiting)
            .map(|(next, _)| next)
            .collect();
        let lane = |racer: Option<&'a RacerRun>| Lane {
            step: id,
            state: step,
            racer,
            gate,
            pit: pit.clone(),
            place: place_of(
                index,
                count,
                racer.map_or(step.status, |racer| racer.status),
                to_gate,
            ),
        };
        if step.racers.is_empty() {
            board.lanes.push(lane(None));
        }
        board
            .lanes
            .extend(step.racers.iter().map(|racer| lane(Some(racer))));
    }
    board.busy = board
        .lanes
        .iter()
        .filter(|lane| lane.status() == StepStatus::Running)
        .count();
    rest(run, &mut board);
    board
}

/// The gates that wait with no lane before them, and the steps that can
/// start but wait for a slot.
fn rest<'a>(run: &'a Run, board: &mut Board<'a>) {
    let passed = |id: &String| run.state.status(id).passed();
    for id in &run.state.order {
        let Some(step) = run.state.steps.get(id) else {
            continue;
        };
        let in_lane = |lane: &Lane<'_>| {
            lane.gate.is_some_and(|(gate, _)| gate == id) || lane.pit.contains(&id)
        };
        if board.lanes.iter().any(in_lane) {
            continue;
        }
        if is_gate_that_waits(step) {
            board.gates.push((id, step));
        } else if step.status == StepStatus::Waiting && step.needs.iter().all(passed) {
            board.pit.push(id);
        }
    }
}

/// The live runs of `project`: each one has agents to show.
pub(super) fn live_runs<'a>(runs: &'a [Run], project: Option<&str>) -> Vec<&'a Run> {
    runs.iter()
        .filter(|run| project == Some(run.state.project.as_str()) && !run.ended())
        .collect()
}
