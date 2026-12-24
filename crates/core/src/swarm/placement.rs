//! Where tasks run: this computer or a verified remote agent. The board
//! stays local; a remote agent gets one prompt per task and returns one
//! reply. Terminator copies no files between computers, so a task runs only
//! on the computer that has the files of the tasks it needs.
//!
//! The tables are separate from `tasks`, and reading never creates them, so
//! older boards stay as they are.
use super::{SwarmError, Task, TaskFilter, TaskState, tasks};
use crate::flow::machines::Turn;
use crate::remote::agent::Target;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Most remote agents in one swarm.
pub const MAX_REMOTE_WORKERS: usize = 16;
/// How the UI and the messages name the computer that runs the board.
pub const HERE: &str = "this computer";

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS placements (
    task_key TEXT PRIMARY KEY,
    run_json TEXT,
    held INTEGER NOT NULL DEFAULT 0,
    local_only INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS remote_workers (
    position INTEGER PRIMARY KEY,
    worker_json TEXT NOT NULL
);
";

/// One verified remote agent that the user selected at Start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteWorker {
    /// The saved SSH host: one computer and one repository on it. All its
    /// agents work in worktrees of that repository.
    pub project: String,
    pub name: String,
    pub target: Target,
}

/// The one turn that a remote agent got for a task. It is saved before the
/// prompt leaves, so a later runner reads this turn and never sends again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRun {
    pub worker: RemoteWorker,
    pub actor: String,
    pub turn: Turn,
    /// The agent has ended this turn, or nobody waits for it any more.
    #[serde(default)]
    pub finished: bool,
    /// Commit of the agent's branch after the turn.
    #[serde(default)]
    pub commit: String,
    /// The turn left changes that are not in a commit. `None`: not known.
    #[serde(default)]
    pub dirty: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub run: Option<RemoteRun>,
    /// Only the owner may continue this task.
    pub held: bool,
    /// The owner continued a held task: it runs on this computer.
    pub local_only: bool,
}

impl Placement {
    /// The agent may still change files for this task.
    #[must_use]
    pub fn in_flight(&self) -> bool {
        self.run.as_ref().is_some_and(|run| !run.finished)
    }
}

/// The task roles that a remote agent matches by agent and model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Roles {
    pub worker: bool,
    pub reviewer: bool,
}

/// A remote agent that can take tasks.
#[derive(Clone, Debug)]
pub struct RemoteAgent {
    pub worker: RemoteWorker,
    pub roles: Roles,
}

/// A claim for a remote agent, with the ID of the turn that will carry it.
#[derive(Clone, Debug)]
pub struct RemoteClaim {
    pub agent: RemoteAgent,
    pub turn: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Here,
    /// Project ID and name of a saved SSH host.
    Host(String, String),
}

impl Place {
    fn label(&self) -> &str {
        match self {
            Self::Here => HERE,
            Self::Host(_, name) => name,
        }
    }

    fn of(run: &RemoteRun) -> Self {
        Self::Host(run.worker.project.clone(), run.worker.name.clone())
    }
}

/// The tasks and placements of a board, read in one transaction.
pub(super) struct Map {
    tasks: BTreeMap<String, Task>,
    placements: BTreeMap<String, Placement>,
}

impl Map {
    pub(super) fn load(conn: &Connection) -> Result<Self, SwarmError> {
        let tasks = tasks::list_tasks(conn, &TaskFilter::default())?;
        Ok(Self {
            tasks: tasks.into_iter().map(|t| (t.key.clone(), t)).collect(),
            placements: read_all(conn)?,
        })
    }

    pub(super) fn needs_done(&self, task: &Task) -> bool {
        task.needs
            .iter()
            .all(|need| self.tasks.get(need).map(|t| t.state) == Some(TaskState::Done))
    }

    /// The computers that hold files this task needs: those of an earlier
    /// attempt and of its `needs`. A task that ran already had the files of
    /// its own needs, so the search stops there. Also collects the remote
    /// agents that made them.
    fn sources(&self, task: &Task) -> (BTreeSet<Place>, BTreeSet<&str>) {
        let (mut places, mut authors) = (BTreeSet::new(), BTreeSet::new());
        if self
            .placements
            .get(&task.key)
            .is_some_and(|place| place.local_only)
        {
            places.insert(Place::Here);
            return (places, authors);
        }
        places.extend(self.home(task));
        let mut seen = BTreeSet::new();
        let mut open: Vec<&str> = task.needs.iter().map(String::as_str).collect();
        while let Some(key) = open.pop() {
            let Some(need) = self.tasks.get(key).filter(|_| seen.insert(key)) else {
                continue;
            };
            match self.home(need) {
                Some(place) => {
                    places.insert(place);
                    if let Some(run) = self.placements.get(key).and_then(|p| p.run.as_ref()) {
                        authors.insert(run.worker.target.session.as_str());
                    }
                }
                None => open.extend(need.needs.iter().map(String::as_str)),
            }
        }
        (places, authors)
    }

    /// Where the last attempt of a task ran. `None`: no agent worked on it,
    /// for example an owner decision.
    fn home(&self, task: &Task) -> Option<Place> {
        let run = self.placements.get(&task.key).and_then(|p| p.run.as_ref());
        run.map(Place::of)
            .or_else(|| (task.attempts > 0).then_some(Place::Here))
    }

    /// Whether this computer (`None`) or a remote agent may take a task
    /// whose needs are done.
    pub(super) fn may_take(&self, task: &Task, agent: Option<&RemoteAgent>) -> bool {
        if self
            .placements
            .get(&task.key)
            .is_some_and(|p| p.held || p.in_flight())
        {
            return false;
        }
        let (places, authors) = self.sources(task);
        let Some(agent) = agent else {
            return places.iter().all(|place| *place == Place::Here);
        };
        let there =
            |place: &Place| matches!(place, Place::Host(id, _) if *id == agent.worker.project);
        if !places.iter().all(there) {
            return false;
        }
        if task.role == "reviewer" {
            // A review needs the change on that computer and another agent
            // than its author. Every other review stays local.
            agent.roles.reviewer
                && !places.is_empty()
                && !authors.contains(agent.worker.target.session.as_str())
        } else {
            agent.roles.worker
        }
    }

    pub(super) fn ready(&self, channel: &str) -> Vec<&Task> {
        let mut ready: Vec<&Task> = self
            .tasks
            .values()
            .filter(|t| t.state == TaskState::Ready && t.channel == channel)
            .filter(|t| self.needs_done(t))
            .collect();
        ready.sort_by(|a, b| (a.created_at, &a.key).cmp(&(b.created_at, &b.key)));
        ready
    }

    fn stuck(&self, task: &Task, agents: &[RemoteAgent]) -> Option<String> {
        if self
            .placements
            .get(&task.key)
            .is_some_and(Placement::in_flight)
        {
            return None;
        }
        let (places, _) = self.sources(task);
        if places.iter().all(|place| *place == Place::Here)
            || agents.iter().any(|agent| self.may_take(task, Some(agent)))
        {
            return None;
        }
        let names: Vec<&str> = places.iter().map(Place::label).collect();
        let problem = if places.len() > 1 {
            format!("It needs files from {}.", names.join(" and "))
        } else if task.role == "reviewer" {
            format!(
                "The change is on {}. No other agent of this swarm there can review it.",
                names.concat()
            )
        } else {
            format!(
                "It needs files on {}. No agent of this swarm can work there now.",
                names.concat()
            )
        };
        Some(format!(
            "{problem} Terminator copies no files between computers. Bring them to this computer (each task shows its folder, branch and commit), then unblock: the task runs on this computer."
        ))
    }
}

/// Ready tasks that no computer of this swarm can take, with the reason.
/// `agents` are the remote agents that can still work.
pub fn stuck(
    conn: &Connection,
    channel: &str,
    agents: &[RemoteAgent],
) -> Result<Vec<(String, String)>, SwarmError> {
    let map = Map::load(conn)?;
    Ok(map
        .ready(channel)
        .into_iter()
        .filter_map(|task| Some((task.key.clone(), map.stuck(task, agents)?)))
        .collect())
}

fn has_tables(conn: &Connection) -> Result<bool, SwarmError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'placements'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn decode<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, SwarmError> {
    serde_json::from_str(raw).map_err(|error| {
        SwarmError::InvalidValue(format!("Unreadable remote task record: {error}"))
    })
}

fn encode<T: Serialize>(value: &T) -> Result<String, SwarmError> {
    serde_json::to_string(value).map_err(|error| SwarmError::InvalidValue(error.to_string()))
}

/// Every placement of the board; empty on an older board. A record that
/// cannot be read is an error: guessing could start a task twice.
pub fn read_all(conn: &Connection) -> Result<BTreeMap<String, Placement>, SwarmError> {
    if !has_tables(conn)? {
        return Ok(BTreeMap::new());
    }
    let mut stmt = conn.prepare("SELECT task_key, run_json, held, local_only FROM placements")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, bool>(2)?,
            row.get::<_, bool>(3)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (key, run, held, local_only) = row?;
        let placement = Placement {
            run: run.as_deref().map(decode).transpose()?,
            held,
            local_only,
        };
        out.insert(key, placement);
    }
    Ok(out)
}

pub fn read(conn: &Connection, key: &str) -> Result<Placement, SwarmError> {
    if !has_tables(conn)? {
        return Ok(Placement::default());
    }
    let row = conn
        .query_row(
            "SELECT run_json, held, local_only FROM placements WHERE task_key = ?1",
            params![key],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((run, held, local_only)) = row else {
        return Ok(Placement::default());
    };
    Ok(Placement {
        run: run.as_deref().map(decode).transpose()?,
        held,
        local_only,
    })
}

pub(super) fn write(conn: &Connection, key: &str, place: &Placement) -> Result<(), SwarmError> {
    if *place == Placement::default() && !has_tables(conn)? {
        return Ok(());
    }
    conn.execute_batch(SCHEMA)?;
    conn.execute(
        "INSERT OR REPLACE INTO placements (task_key, run_json, held, local_only)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            key,
            place.run.as_ref().map(encode).transpose()?,
            place.held,
            place.local_only
        ],
    )?;
    Ok(())
}

/// Updates the turn record of a task, if it is still the task's turn.
pub fn save_run(conn: &Connection, key: &str, run: &RemoteRun) -> Result<(), SwarmError> {
    let mut place = read(conn, key)?;
    if place.run.as_ref().map(|old| &old.turn.id) == Some(&run.turn.id) {
        place.run = Some(run.clone());
        write(conn, key, &place)?;
    }
    Ok(())
}

/// Refuses a change by anyone but the owner or the claim holder while a
/// remote agent may still work on the task, or while the task waits for the
/// owner. Otherwise a second agent could get work that the first one did.
pub(super) fn check_actor(place: &Placement, task: &Task, actor: &str) -> Result<(), SwarmError> {
    let holder = task.state == TaskState::Claimed && task.claimed_by.as_deref() == Some(actor);
    if actor == "owner" || holder || !(place.held || place.in_flight()) {
        return Ok(());
    }
    Err(owner_only(&task.key))
}

fn owner_only(key: &str) -> SwarmError {
    SwarmError::InvalidTransition(format!(
        "Task \"{key}\" ran on another computer, and its agent may have changed files. Only the owner can continue it, on the board or with `swarm reopen`"
    ))
}

/// [`check_actor`] for commands that agents can call: the name they give is
/// no proof, so `owner` does not help.
pub fn check_agent(conn: &Connection, key: &str) -> Result<(), SwarmError> {
    let place = read(conn, key)?;
    if place.held || place.in_flight() {
        return Err(owner_only(key));
    }
    Ok(())
}

/// The remote agents that the user selected at Start.
pub fn workers(conn: &Connection) -> Result<Vec<RemoteWorker>, SwarmError> {
    if !has_tables(conn)? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare("SELECT worker_json FROM remote_workers ORDER BY position")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(decode(&row?)?);
    }
    Ok(out)
}

/// Saves the remote agents of a new board.
pub fn set_workers(conn: &Connection, workers: &[RemoteWorker]) -> Result<(), SwarmError> {
    if workers.is_empty() {
        return Ok(());
    }
    if workers.len() > MAX_REMOTE_WORKERS {
        return Err(SwarmError::InvalidValue(format!(
            "Select at most {MAX_REMOTE_WORKERS} remote agents"
        )));
    }
    conn.execute_batch(SCHEMA)?;
    for (position, worker) in workers.iter().enumerate() {
        conn.execute(
            "INSERT INTO remote_workers (position, worker_json) VALUES (?1, ?2)",
            params![i64::try_from(position).unwrap_or(0), encode(worker)?],
        )?;
    }
    Ok(())
}
