//! One turn of a verified remote agent, for the flow runner and the swarm
//! runner. The prompt leaves once. A lost reply causes only read-only polls
//! of the same turn. Network I/O stays off the runner loops.
use super::lookup::Ctl;
use anyhow::Result;
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use terminator_core::{
    Paths, State,
    flow::machines::Turn,
    now,
    remote::agent::{self, Action, CallError, Phase, Report, Target},
};

const POLL_EVERY: Duration = Duration::from_secs(3);

pub(super) type Reply = Result<Report, CallError>;

/// The way to remote agents. Tests replace the daemon.
pub(super) trait Link {
    fn send(&self, session: &str, action: Action) -> Result<Receiver<Reply>>;
    /// Asks whether `target` is still the same verified agent and is free.
    /// `Uncertain`: no contact or busy, ask again later. Any other error stays.
    fn preflight(&self, target: &Target) -> Result<Receiver<Result<(), CallError>>>;
}

pub(super) struct DaemonLink(pub(super) Paths);

fn background<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<Receiver<T>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("remote-agent".into())
        .spawn(move || {
            let _ = tx.send(job());
        })?;
    Ok(rx)
}

/// A lost SSH connection is not the end: the worker finishes its turn, and
/// the daemon still reads it.
fn session_ended(state: &State, session: &str) -> bool {
    match state.sessions.iter().find(|s| s.id == session) {
        Some(s) => !s.lifecycle.live() && !agent::connection_lost(s),
        None => state.generations.iter().all(|owner| owner.error.is_none()),
    }
}

fn request(paths: &Paths, session: &str, action: Action) -> Reply {
    match agent::request(paths, session, action) {
        Err(CallError::Uncertain(_))
            if Ctl::snapshot(paths).is_ok_and(|s| session_ended(&s, session)) =>
        {
            Err(CallError::Ended)
        }
        other => other,
    }
}

fn check(paths: &Paths, target: &Target) -> Result<(), CallError> {
    let state = Ctl::snapshot(paths).map_err(|error| CallError::Uncertain(format!("{error:#}")))?;
    let live = |s: &&terminator_core::Session| {
        s.id == target.session
            && s.lifecycle.live()
            && s.remote.as_ref().is_some_and(|remote| remote.agent)
    };
    let Some(session) = state.sessions.iter().find(live) else {
        // A daemon that cannot answer now can still own the session.
        return Err(if state.generations.iter().any(|g| g.error.is_some()) {
            CallError::Uncertain("The session service did not answer".into())
        } else {
            CallError::Ended
        });
    };
    let report = request(paths, &target.session, Action::Preflight)?;
    if matches!(
        report.phase,
        Phase::SettingUp | Phase::Verifying | Phase::Running
    ) {
        return Err(CallError::Uncertain(format!(
            "The agent on {} is busy",
            target.host
        )));
    }
    if report.target(session).as_ref() == Some(target) {
        Ok(())
    } else {
        Err(CallError::Refused(format!(
            "Verify the agent on {} again",
            target.host
        )))
    }
}

impl Link for DaemonLink {
    fn send(&self, session: &str, action: Action) -> Result<Receiver<Reply>> {
        let (paths, session) = (self.0.clone(), session.to_owned());
        background(move || request(&paths, &session, action))
    }

    fn preflight(&self, target: &Target) -> Result<Receiver<Result<(), CallError>>> {
        let (paths, target) = (self.0.clone(), target.clone());
        background(move || check(&paths, &target))
    }
}

/// What one look at a turn found.
#[derive(Debug)]
pub(super) enum Event {
    /// No new report.
    Waiting,
    Running,
    /// No contact. The agent may still work.
    Unknown,
    /// The report has a result.
    Done(Box<Report>),
    Failed(Box<Report>),
    Refused {
        reason: String,
        /// The host refused the prompt itself, so nothing started.
        prompt: bool,
    },
    Ended,
    /// The reply is not from this agent or not about this turn.
    Wrong(&'static str),
}

/// The call that is open for one turn.
#[derive(Default)]
pub(super) struct Call {
    open: Option<Receiver<Reply>>,
    prompt: bool,
    checked: Option<Instant>,
}

impl Call {
    /// Sends the prompt of `turn`. The caller saved the turn before this.
    pub(super) fn run(link: &dyn Link, turn: &Turn, prompt: String) -> Result<Self> {
        let action = Action::Run {
            target: turn.target.clone(),
            turn: turn.id.clone(),
            prompt,
        };
        Ok(Self::waiting(link.send(&turn.target.session, action)?))
    }

    /// Reads a turn whose prompt an earlier runner sent.
    pub(super) fn resume() -> Self {
        Self::default()
    }

    pub(super) fn waiting(open: Receiver<Reply>) -> Self {
        Self {
            open: Some(open),
            prompt: true,
            checked: None,
        }
    }

    pub(super) fn poll(&mut self, link: &dyn Link, turn: &mut Turn) -> Event {
        let Some(rx) = &self.open else {
            if self.checked.is_some_and(|at| at.elapsed() < POLL_EVERY) {
                return Event::Waiting;
            }
            let poll = Action::Poll {
                turn: turn.id.clone(),
            };
            self.prompt = false;
            return match link.send(&turn.target.session, poll) {
                Ok(rx) => {
                    self.open = Some(rx);
                    Event::Waiting
                }
                Err(_) => Event::Wrong("Unknown. Check the original agent."),
            };
        };
        let reply = match rx.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return Event::Waiting,
            Err(TryRecvError::Disconnected) => Err(CallError::Uncertain("No reply".into())),
        };
        self.open = None;
        self.checked = Some(Instant::now());
        turn.unknown = matches!(reply, Err(CallError::Uncertain(_)));
        match reply {
            Err(CallError::Uncertain(_)) => Event::Unknown,
            Err(CallError::Ended) => Event::Ended,
            Err(CallError::Refused(reason)) => Event::Refused {
                reason,
                prompt: self.prompt,
            },
            Ok(report) if !matches_turn(&report, turn) => {
                Event::Wrong("Wrong agent or turn. Check the original session.")
            }
            Ok(report) => {
                turn.last_report = Some(now());
                match report.phase {
                    Phase::Running => Event::Running,
                    Phase::Done if !report.result.is_empty() => Event::Done(Box::new(report)),
                    Phase::Failed => Event::Failed(Box::new(report)),
                    _ => Event::Wrong("Unexpected agent state. Check the original session."),
                }
            }
        }
    }
}

fn matches_turn(report: &Report, turn: &Turn) -> bool {
    report.verified()
        && report.challenge == turn.target.challenge
        && report.turn == turn.id
        && report.session == turn.target.session
        && report.thread == turn.target.thread
        && report.provider == Some(turn.target.provider)
        && report.model == turn.target.model
        && report.head == turn.target.head
        && report.folder == turn.target.folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_ssh_terminal_is_still_polled_but_a_lost_mosh_one_ended() {
        for (transport, exit, ended) in [
            (agent::Transport::Ssh, 255, false),
            (agent::Transport::Ssh, 0, true),
            (agent::Transport::Mosh, 255, true),
        ] {
            let session = serde_json::json!({
                "id": "s1", "project_id": "p", "label": "agent", "cwd": "/",
                "kind": terminator_core::SessionKind::Shell, "file": null,
                "lifecycle": terminator_core::Lifecycle::Ended, "created": 0,
                "exit_code": exit, "rows": 24, "cols": 80, "generation": "g",
                "truncated": false, "cwd_confirmed": false, "remote": {
                    "agent": true, "transport": transport, "ssh": {"host": "h"},
                    "root": "/", "cwd": "/", "editor_socket": null
                }
            });
            let state = State {
                sessions: vec![serde_json::from_value(session).unwrap()],
                ..Default::default()
            };
            assert_eq!(session_ended(&state, "s1"), ended, "{transport:?} {exit}");
            assert!(session_ended(&state, "closed"));
        }
    }
}
