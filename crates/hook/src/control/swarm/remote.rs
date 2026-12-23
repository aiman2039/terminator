//! Remote agents of a swarm. The runner claims a task on the local board,
//! sends it once, and polls that turn until it has a result. The remote
//! side gets no access to the board or to this computer. When a result
//! cannot be read, the task waits for the owner.
use super::{
    super::remote_turn::{Call, Link},
    remote_work::{End, Outcome, Work, prompt},
};
use anyhow::{Result, ensure};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use terminator_core::{
    flow::machines::Wanted,
    id,
    remote::agent::{CallError, clean_text},
    swarm::{
        BlockInput, BlockKind, BoardConfig, CHANNEL_WORK, ClaimRequest, NewEvent, db, events,
        placement::{self, RemoteAgent, RemoteClaim, RemoteWorker, Roles},
        tasks, transitions,
    },
};

/// Before the next check of an agent that did not answer or was busy.
const CHECK_AGAIN: Duration = Duration::from_secs(15);
pub(super) struct Board<'a> {
    pub(super) dir: &'a Path,
    pub(super) config: &'a BoardConfig,
}

impl Board<'_> {
    pub(super) fn event(&self, key: Option<&str>, summary: &str) {
        if let Ok(conn) = db::open_db(self.dir) {
            let _ = events::record_event(
                &conn,
                &NewEvent {
                    event_type: "remote_agent",
                    channel: CHANNEL_WORK,
                    task_key: key,
                    actor: "system",
                    summary,
                },
            );
        }
    }
}

pub(super) struct Pool {
    link: Box<dyn Link>,
    slots: Vec<Slot>,
}

struct Slot {
    agent: RemoteAgent,
    state: State,
    check_after: Option<Instant>,
    /// The last problem that the board shows.
    told: String,
    /// The session ended or is not the verified agent any more.
    gone: bool,
}

enum State {
    Idle,
    Checking(Receiver<Result<(), CallError>>),
    Working(Box<Work>),
}

impl Pool {
    /// The saved remote agents of a board, with the turns that an earlier
    /// runner did not finish. Those are only read, never sent again.
    pub(super) fn open(dir: &Path, config: &BoardConfig, link: Box<dyn Link>) -> Result<Self> {
        let conn = db::open_db(dir)?;
        let worker = Wanted::from_command(&config.worker_command);
        let reviewer = match &config.reviewer_command {
            Some(command) => Wanted::from_command(command),
            None => worker.clone(),
        };
        let accepts = |wanted: &Option<Wanted>, agent: &RemoteWorker| {
            wanted.as_ref().is_some_and(|w| w.accepts(&agent.target))
        };
        let mut slots: Vec<Slot> = placement::workers(&conn)?
            .into_iter()
            .map(|saved| Slot {
                agent: RemoteAgent {
                    roles: Roles {
                        worker: accepts(&worker, &saved),
                        reviewer: accepts(&reviewer, &saved),
                    },
                    worker: saved,
                },
                state: State::Idle,
                check_after: None,
                told: String::new(),
                gone: false,
            })
            .collect();
        for (key, place) in placement::read_all(&conn)? {
            let Some(run) = place.run.filter(|run| !run.finished) else {
                continue;
            };
            let slot = slots
                .iter_mut()
                .find(|slot| slot.agent.worker.target.session == run.worker.target.session);
            ensure!(slot.is_some(), "Task \"{key}\" has an unknown remote agent");
            if let Some(slot) = slot {
                slot.state = State::Working(Box::new(Work::new(key, run, Call::resume())));
            }
        }
        Ok(Self { link, slots })
    }

    /// The computers of this pool, for the lead.
    pub(super) fn names(&self) -> Vec<&str> {
        let names: BTreeSet<&str> = self
            .slots
            .iter()
            .map(|slot| slot.agent.worker.name.as_str())
            .collect();
        names.into_iter().collect()
    }

    /// One look at every agent. An error of the board changes nothing: the
    /// next look tries again.
    pub(super) fn tick(&mut self, board: &Board<'_>, next_number: &mut u64) {
        if self.slots.is_empty() {
            return;
        }
        for slot in &mut self.slots {
            slot.step(self.link.as_ref(), board, next_number);
        }
        let _ = self.hold_stuck(board);
    }

    /// Tasks whose files no agent of this swarm can reach wait for the owner.
    fn hold_stuck(&self, board: &Board<'_>) -> Result<()> {
        let able: Vec<RemoteAgent> = self
            .slots
            .iter()
            .filter(|slot| !slot.gone)
            .map(|slot| slot.agent.clone())
            .collect();
        let mut conn = db::open_db(board.dir)?;
        for (key, reason) in placement::stuck(&conn, CHANNEL_WORK, &able)? {
            transitions::hold_task(
                &mut conn,
                &BlockInput {
                    task_key: &key,
                    actor: "system",
                    reason: &reason,
                    kind: BlockKind::NeedsInput,
                },
            )?;
        }
        Ok(())
    }

    /// The runner stops. A remote agent finishes its turn on its host, and
    /// Resume reads that turn.
    pub(super) fn leave(&self, board: &Board<'_>) {
        for slot in &self.slots {
            if let State::Working(work) = &slot.state {
                board.event(
                    Some(&work.key),
                    &format!(
                        "The agent on {} still works on \"{}\". Resume reads its result",
                        slot.agent.worker.name, work.key
                    ),
                );
            }
        }
    }
}

impl Slot {
    fn step(&mut self, link: &dyn Link, board: &Board<'_>, next_number: &mut u64) {
        self.state = match std::mem::replace(&mut self.state, State::Idle) {
            State::Idle => self.look_for_work(link, board),
            State::Checking(rx) => match rx.try_recv() {
                Err(TryRecvError::Empty) => State::Checking(rx),
                Err(TryRecvError::Disconnected) => {
                    self.unready(board, &CallError::Uncertain("No reply".into()))
                }
                Ok(Err(error)) => self.unready(board, &error),
                Ok(Ok(())) => {
                    self.told.clear();
                    self.take(link, board, next_number)
                        .map_or(State::Idle, |work| State::Working(Box::new(work)))
                }
            },
            State::Working(mut work) => {
                self.gone |= work.look(link, board);
                if work.outcome.is_some() && work.settle(board).is_ok() {
                    State::Idle
                } else {
                    State::Working(work)
                }
            }
        };
    }

    /// Asks the agent only when it could take a task now.
    fn look_for_work(&mut self, link: &dyn Link, board: &Board<'_>) -> State {
        if self.gone || self.check_after.is_some_and(|at| Instant::now() < at) {
            return State::Idle;
        }
        let wanted = db::open_db(board.dir)
            .and_then(|conn| tasks::claimable(&conn, CHANNEL_WORK, &self.agent))
            .unwrap_or(false);
        if !wanted {
            return State::Idle;
        }
        link.preflight(&self.agent.worker.target)
            .map_or(State::Idle, State::Checking)
    }

    fn unready(&mut self, board: &Board<'_>, error: &CallError) -> State {
        self.check_after = Instant::now().checked_add(CHECK_AGAIN);
        self.gone = !matches!(error, CallError::Uncertain(_));
        let (text, _) = clean_text(&error.to_string(), 300);
        if self.told != text {
            board.event(
                None,
                &format!(
                    "{}: {}{}",
                    self.agent.worker.name,
                    terminator_core::one_line(&text),
                    if self.gone {
                        ". This agent gets no more tasks of this swarm"
                    } else {
                        ""
                    }
                ),
            );
            self.told = text;
        }
        State::Idle
    }

    /// Claims a task, saves its turn, and then sends the prompt once.
    fn take(&self, link: &dyn Link, board: &Board<'_>, next_number: &mut u64) -> Option<Work> {
        let mut conn = db::open_db(board.dir).ok()?;
        let actor = format!("remote-{next_number}");
        let request = ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: None,
            actor: actor.clone(),
            lease_secs: board.config.lease_secs,
            worktree_name: None,
            remote: Some(RemoteClaim {
                agent: self.agent.clone(),
                turn: id(),
            }),
        };
        let task = tasks::claim_next(&mut conn, &request).ok()??;
        *next_number = next_number.saturating_add(1);
        let run = placement::read(&conn, &task.key).ok()?.run?;
        let sent = prompt(board, &task, &actor).and_then(|text| Call::run(link, &run.turn, text));
        Some(match sent {
            Ok(call) => Work::new(task.key, run, call),
            Err(error) => {
                let text = format!("The task was not sent: {error:#}");
                let mut work = Work::new(task.key, run, Call::resume());
                work.outcome = Some(Outcome::new(End::Failed, &text));
                work
            }
        })
    }
}
