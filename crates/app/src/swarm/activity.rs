//! One status line under the goal that says what the swarm is doing right
//! now, so an empty or quiet board never looks stuck.
use super::SwarmAct;
use crate::*;
use terminator_core::AgentState;
use terminator_core::swarm::{BoardSnapshot, RunnerStatus, TaskState, events};

/// What the board shows about the swarm's current phase.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// The runner is up but the lead terminal does not exist yet.
    StartingLead,
    /// The runner could not start the lead agent.
    LeadFailed,
    /// The lead is working and has not created a task yet.
    Planning,
    /// The lead stopped to ask the user something.
    LeadWaiting,
    /// The lead ended and left the board empty.
    LeadIdleNoTasks,
    /// No lead: the owner adds tasks by hand.
    NoLead,
    /// Tasks exist; workers pick them up.
    Working {
        claimed: usize,
        ready: usize,
        blocked: usize,
    },
    /// Nothing can run until the user retries the failed tasks.
    Stalled {
        failed: usize,
    },
    /// Every task is done or failed.
    Finished,
    Stopped,
}

/// `lead` is the lead agent's newest hook state, when known.
pub(super) fn phase(board: &BoardSnapshot, lead: Option<AgentState>) -> Phase {
    if board.status != RunnerStatus::Running {
        return Phase::Stopped;
    }
    let count = |state| board.tasks.iter().filter(|t| t.state == state).count();
    let lead_waiting = matches!(
        lead,
        Some(AgentState::WaitingInput | AgentState::WaitingPermission)
    );
    if board.tasks.is_empty() {
        return match (&board.config.lead_session, lead) {
            _ if lead_waiting => Phase::LeadWaiting,
            (None, _) if board.config.lead_command.is_some() && lead_failed(board) => {
                Phase::LeadFailed
            }
            (None, _) if board.config.lead_command.is_some() => Phase::StartingLead,
            (None, _) => Phase::NoLead,
            (Some(_), Some(AgentState::Completed | AgentState::Failed | AgentState::Stopped)) => {
                Phase::LeadIdleNoTasks
            }
            (Some(_), _) => Phase::Planning,
        };
    }
    if lead_waiting {
        return Phase::LeadWaiting;
    }
    let (claimed, ready, blocked) = (
        count(TaskState::Claimed),
        count(TaskState::Ready),
        count(TaskState::Blocked),
    );
    let failed = count(TaskState::Failed);
    if failed > 0 && claimed == 0 && !can_claim(board) {
        Phase::Stalled { failed }
    } else if claimed == 0 && ready == 0 && blocked == 0 {
        Phase::Finished
    } else {
        Phase::Working {
            claimed,
            ready,
            blocked,
        }
    }
}

/// Whether a worker can take a task now: it is ready and its needs are done.
fn can_claim(board: &BoardSnapshot) -> bool {
    let done = |key: &String| {
        board
            .tasks
            .iter()
            .any(|t| t.key == *key && t.state == TaskState::Done)
    };
    board
        .tasks
        .iter()
        .any(|t| t.state == TaskState::Ready && t.needs.iter().all(done))
}

/// True when this run's lead launch failed: a lead failure is newer than
/// the last runner stop.
fn lead_failed(board: &BoardSnapshot) -> bool {
    board
        .recent_events
        .iter()
        .rev()
        .find(|e| matches!(e.event_type.as_str(), events::LEAD_FAILED | "swarm_stopped"))
        .is_some_and(|e| e.event_type == events::LEAD_FAILED)
}

fn describe(phase: &Phase, age: &str) -> String {
    match phase {
        Phase::StartingLead => "Starting the lead agent…".to_owned(),
        Phase::LeadFailed => {
            "The lead agent did not start. Add tasks below or stop and resume the swarm.".to_owned()
        }
        Phase::Planning => {
            format!("Lead is planning the work ({age}). Tasks appear here as it creates them.")
        }
        Phase::LeadWaiting => "Lead is waiting for your answer in its terminal.".to_owned(),
        Phase::LeadIdleNoTasks => {
            "Lead stopped without creating tasks. Check its terminal or add a task below."
                .to_owned()
        }
        Phase::NoLead => "No lead agent. Add tasks below; workers pick them up.".to_owned(),
        Phase::Working {
            claimed,
            ready,
            blocked,
        } => {
            let mut parts = vec![format!("{claimed} working")];
            if *ready > 0 {
                parts.push(format!("{ready} queued"));
            }
            if *blocked > 0 {
                parts.push(format!("{blocked} blocked"));
            }
            parts.join(" · ")
        }
        Phase::Stalled { failed } => {
            let noun = if *failed == 1 { "task" } else { "tasks" };
            format!(
                "{failed} {noun} failed and no other task can start. The cards show why; fix it, then retry."
            )
        }
        Phase::Finished => "All tasks finished. Lead is reviewing the results.".to_owned(),
        Phase::Stopped => "Swarm stopped.".to_owned(),
    }
}

impl App {
    pub(super) fn paint_swarm_activity(
        &self,
        ui: &mut egui::Ui,
        board: &BoardSnapshot,
        act: &mut Option<SwarmAct>,
    ) {
        let lead = board
            .config
            .lead_session
            .as_deref()
            .and_then(|sid| self.hook_agent_state(sid));
        let phase = phase(board, lead);
        let now = terminator_core::now();
        let age = agent_presence::short_age(board.config.created_at, now);
        let busy = matches!(
            phase,
            Phase::StartingLead | Phase::Planning | Phase::Working { .. }
        );
        let warn = matches!(
            phase,
            Phase::LeadWaiting | Phase::LeadIdleNoTasks | Phase::LeadFailed | Phase::Stalled { .. }
        );
        ui.horizontal_wrapped(|ui| {
            if busy {
                ui.add(egui::Spinner::new().size(crate::appearance::FONT_SMALL));
            }
            let text = describe(&phase, &age);
            if warn {
                ui.colored_label(ui.visuals().warn_fg_color, text);
            } else {
                ui.label(text);
            }
            if warn
                && let Some(sid) = &board.config.lead_session
                && ui.small_button("Open lead terminal").clicked()
            {
                *act = Some(SwarmAct::FocusSession(sid.clone()));
            }
            // Newest board event (the list is oldest first), so progress
            // shows between column moves.
            if let Some(event) = board.recent_events.last() {
                ui.weak(format!(
                    "Latest: {} · {} ago",
                    terminator_core::one_line(&event.summary),
                    agent_presence::short_age(event.created_at, now)
                ));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminator_core::swarm::{BoardConfig, Task};

    fn board(lead_session: Option<&str>, tasks: &[TaskState]) -> BoardSnapshot {
        BoardSnapshot {
            dir: "/tmp/b".into(),
            config: BoardConfig {
                id: "b".into(),
                name: "b".into(),
                goal: "g".into(),
                project_id: "p".into(),
                project_path: "/tmp".into(),
                lead_command: Some("claude".into()),
                worker_command: "claude".into(),
                reviewer_command: None,
                max_workers: 3,
                lease_secs: 300,
                auto_worktree: true,
                lead_session: lead_session.map(str::to_owned),
                created_at: 0,
                ended: false,
            },
            status: RunnerStatus::Running,
            cursor: 0,
            tasks: tasks
                .iter()
                .enumerate()
                .map(|(i, state)| Task {
                    key: format!("t{i}"),
                    channel: "work".into(),
                    role: "worker".into(),
                    brief: String::new(),
                    state: *state,
                    labels: Default::default(),
                    needs: Vec::new(),
                    claimed_by: None,
                    lease_until: None,
                    block_kind: None,
                    block_reason: None,
                    result_note: None,
                    worktree_name: None,
                    worktree_path: None,
                    session_id: None,
                    created_by: "lead".into(),
                    created_at: 0,
                    updated_at: 0,
                    attempts: 0,
                })
                .collect(),
            messages: Default::default(),
            recent_events: Vec::new(),
            placements: Default::default(),
            remote_workers: Vec::new(),
        }
    }

    #[test]
    fn empty_board_says_the_lead_is_planning() {
        assert_eq!(phase(&board(None, &[]), None), Phase::StartingLead);
        assert_eq!(phase(&board(Some("s"), &[]), None), Phase::Planning);
        assert_eq!(
            phase(&board(Some("s"), &[]), Some(AgentState::Running)),
            Phase::Planning
        );
        assert_eq!(
            phase(&board(Some("s"), &[]), Some(AgentState::WaitingPermission)),
            Phase::LeadWaiting
        );
        assert_eq!(
            phase(&board(Some("s"), &[]), Some(AgentState::Completed)),
            Phase::LeadIdleNoTasks
        );
    }

    #[test]
    fn failed_lead_launch_stops_the_spinner() {
        let event = |seq, kind: &str| terminator_core::swarm::BoardEvent {
            seq,
            event_type: kind.into(),
            channel: "work".into(),
            task_key: None,
            actor: "system".into(),
            summary: String::new(),
            created_at: 0,
        };
        let mut b = board(None, &[]);
        b.recent_events = vec![event(1, events::LEAD_FAILED)];
        assert_eq!(phase(&b, None), Phase::LeadFailed);
        // A later stop means a resumed run is starting the lead again.
        b.recent_events.push(event(2, "swarm_stopped"));
        assert_eq!(phase(&b, None), Phase::StartingLead);
    }

    #[test]
    fn busy_board_counts_tasks() {
        let b = board(
            Some("s"),
            &[TaskState::Claimed, TaskState::Ready, TaskState::Done],
        );
        assert_eq!(
            phase(&b, Some(AgentState::Running)),
            Phase::Working {
                claimed: 1,
                ready: 1,
                blocked: 0
            }
        );
        let done = board(Some("s"), &[TaskState::Done, TaskState::Failed]);
        assert_eq!(phase(&done, None), Phase::Stalled { failed: 1 });
        let done = board(Some("s"), &[TaskState::Done]);
        assert_eq!(phase(&done, None), Phase::Finished);
        // A ready task that needs a failed one cannot start.
        let mut stuck = board(Some("s"), &[TaskState::Failed, TaskState::Ready]);
        assert!(matches!(phase(&stuck, None), Phase::Working { .. }));
        stuck.tasks[1].needs = vec!["t0".into()];
        assert_eq!(phase(&stuck, None), Phase::Stalled { failed: 1 });
        let mut stopped = board(Some("s"), &[]);
        stopped.status = RunnerStatus::Stopped;
        assert_eq!(phase(&stopped, None), Phase::Stopped);
    }
}
