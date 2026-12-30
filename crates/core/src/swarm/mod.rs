//! Local Agent Swarm board: shared task queue, leases, dependencies,
//! ordered per-task threads, and cursor-based events backed by SQLite.
//!
//! Each swarm lives under `$data/swarms/<board_id>/`:
//! - `board.sqlite` (WAL mode, 0600 permissions) holds metadata, tasks,
//!   threads, and events.
//! - `runner.lock` is held exclusively by `terminator-hook swarm start`
//!   while the worker pool runner lives.
//! - `cancel` and `limit` control files mirror `terminator_core::flow`.
pub mod claims;
pub mod db;
pub mod decision;
pub mod events;
pub mod placement;
#[cfg(test)]
mod placement_tests;
pub mod prompts;
pub mod sessions;
pub mod tasks;
#[cfg(test)]
mod tests;
pub mod transitions;
pub mod worktree;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Folder under `$data` that stores swarm boards.
pub const SWARM_DIR: &str = "swarms";
/// SQLite file name inside one board folder.
pub const DB_FILE: &str = "board.sqlite";
/// Exclusive lock file held by the live swarm runner.
pub const RUNNER_LOCK: &str = "runner.lock";
/// Cancel marker file inside a board folder.
pub const CANCEL_FILE: &str = "cancel";
/// Live worker pool limit file inside a board folder.
pub const LIMIT_FILE: &str = "limit";
/// Default work channel.
pub const CHANNEL_WORK: &str = "work";
/// Channel for questions that require the human owner.
pub const CHANNEL_DECISIONS: &str = "decisions";
/// Default worker pool size.
pub const DEFAULT_WORKERS: u32 = 3;
/// Maximum worker pool size.
pub const MAX_WORKERS: u32 = 16;
/// Default task lease duration in seconds (5 minutes).
pub const DEFAULT_LEASE_SECS: u64 = 300;
/// Maximum task lease duration in seconds (4 hours).
pub const MAX_LEASE_SECS: u64 = 4 * 3600;
/// Maximum tasks in one board.
pub const MAX_TASKS: usize = 512;
/// Maximum bytes for a brief, message, or goal.
pub const MAX_TEXT: usize = 32 * 1024;
/// Maximum length of a board ID, task key, or actor name.
pub const MAX_ID: usize = 64;

/// Lifecycle state of one task on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Ready,
    Claimed,
    Blocked,
    Done,
    Failed,
}

impl TaskState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Claimed => "claimed",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, SwarmError> {
        match raw {
            "ready" => Ok(Self::Ready),
            "claimed" => Ok(Self::Claimed),
            "blocked" => Ok(Self::Blocked),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            other => Err(SwarmError::InvalidValue(format!(
                "Unknown task state \"{other}\""
            ))),
        }
    }
}

/// Why a task is blocked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    NeedsInput,
    AwaitingApproval,
    Paused,
}

impl BlockKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NeedsInput => "needs_input",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Paused => "paused",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, SwarmError> {
        match raw {
            "needs_input" => Ok(Self::NeedsInput),
            "awaiting_approval" => Ok(Self::AwaitingApproval),
            "paused" => Ok(Self::Paused),
            other => Err(SwarmError::InvalidValue(format!(
                "Unknown block kind \"{other}\""
            ))),
        }
    }
}

/// Status of the swarm pool runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerStatus {
    Running,
    Stopped,
    RunnerGone,
}

impl RunnerStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::RunnerGone => "stopped (runner gone)",
        }
    }

    pub const fn ended(self) -> bool {
        !matches!(self, Self::Running)
    }
}

/// Persistent configuration of a swarm board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardConfig {
    pub id: String,
    pub name: String,
    pub goal: String,
    pub project_id: String,
    pub project_path: PathBuf,
    pub lead_command: Option<String>,
    pub worker_command: String,
    pub reviewer_command: Option<String>,
    pub max_workers: u32,
    pub lease_secs: u64,
    pub auto_worktree: bool,
    pub lead_session: Option<String>,
    pub created_at: u64,
    pub ended: bool,
}

/// One task on the board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub key: String,
    pub channel: String,
    pub role: String,
    pub brief: String,
    pub state: TaskState,
    pub labels: BTreeMap<String, String>,
    pub needs: Vec<String>,
    pub claimed_by: Option<String>,
    pub lease_until: Option<u64>,
    pub block_kind: Option<BlockKind>,
    pub block_reason: Option<String>,
    pub result_note: Option<String>,
    pub worktree_name: Option<String>,
    pub worktree_path: Option<PathBuf>,
    pub session_id: Option<String>,
    pub created_by: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub attempts: u32,
}

/// One ordered message in a task thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMessage {
    pub id: i64,
    pub task_key: String,
    pub channel: String,
    pub author: String,
    pub body: String,
    pub created_at: u64,
}

/// One ordered event in the board log (with monotonic `seq` cursor).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardEvent {
    pub seq: i64,
    pub event_type: String,
    pub channel: String,
    pub task_key: Option<String>,
    pub actor: String,
    pub summary: String,
    pub created_at: u64,
}

/// Input to create one task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTask {
    pub key: String,
    #[serde(default = "default_work_channel")]
    pub channel: String,
    #[serde(default = "default_worker_role")]
    pub role: String,
    pub brief: String,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default = "default_lead_actor")]
    pub created_by: String,
}

fn default_work_channel() -> String {
    CHANNEL_WORK.to_owned()
}

fn default_worker_role() -> String {
    "worker".to_owned()
}

fn default_lead_actor() -> String {
    "lead".to_owned()
}

/// Filter for listing tasks.
#[derive(Clone, Debug, Default)]
pub struct TaskFilter {
    pub channel: Option<String>,
    pub state: Option<TaskState>,
    pub role: Option<String>,
    pub label: Option<(String, String)>,
}

/// Parameters for claiming a ready task.
#[derive(Clone, Debug)]
pub struct ClaimRequest {
    pub channel: String,
    pub role: Option<String>,
    pub actor: String,
    pub lease_secs: u64,
    pub worktree_name: Option<String>,
    /// The remote agent that takes the task; `None`: this computer.
    pub remote: Option<placement::RemoteClaim>,
}

/// Runtime metadata attached to a claimed task.
#[derive(Clone, Debug)]
pub struct RuntimeInfo<'a> {
    pub task_key: &'a str,
    pub session_id: Option<&'a str>,
    pub worktree_name: Option<&'a str>,
    pub worktree_path: Option<&'a std::path::Path>,
}

/// Parameters for settling a task as `done` or `failed`.
#[derive(Clone, Debug)]
pub struct SettleInput<'a> {
    pub task_key: &'a str,
    pub done: bool,
    pub actor: &'a str,
    pub note: Option<&'a str>,
}

/// Parameters for blocking a task.
#[derive(Clone, Debug)]
pub struct BlockInput<'a> {
    pub task_key: &'a str,
    pub actor: &'a str,
    pub reason: &'a str,
    pub kind: BlockKind,
}

/// Parameters for unblocking, answering, or reopening a task.
#[derive(Clone, Debug)]
pub struct UnblockInput<'a> {
    pub task_key: &'a str,
    pub actor: &'a str,
    pub answer: Option<&'a str>,
    pub mark_done: bool,
}

/// Parameters for escalating an owner decision.
#[derive(Clone, Debug)]
pub struct EscalateInput<'a> {
    pub key: &'a str,
    pub actor: &'a str,
    pub question: &'a str,
    pub recommendation: Option<&'a str>,
}

/// Parameters for recording one board event.
#[derive(Clone, Debug)]
pub struct NewEvent<'a> {
    pub event_type: &'a str,
    pub channel: &'a str,
    pub task_key: Option<&'a str>,
    pub actor: &'a str,
    pub summary: &'a str,
}

/// Query options for reading board events after a cursor.
#[derive(Clone, Debug)]
pub struct EventQuery<'a> {
    pub cursor: i64,
    pub channel: Option<&'a str>,
    pub types: &'a [String],
    pub limit: usize,
}

/// Full read-only snapshot of one board for CLI status and GUI rendering.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoardSnapshot {
    pub dir: PathBuf,
    pub config: BoardConfig,
    pub status: RunnerStatus,
    pub cursor: i64,
    pub tasks: Vec<Task>,
    pub messages: BTreeMap<String, Vec<TaskMessage>>,
    pub recent_events: Vec<BoardEvent>,
    /// Where tasks ran, for tasks that a remote agent took or the owner holds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub placements: BTreeMap<String, placement::Placement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_workers: Vec<placement::RemoteWorker>,
}

/// Lightweight summary of a board for listing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoardSummary {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub project_path: PathBuf,
    pub status: RunnerStatus,
    pub ready: usize,
    pub claimed: usize,
    pub blocked: usize,
    pub done: usize,
    pub failed: usize,
    pub created_at: u64,
}

/// Errors produced by swarm board operations.
#[derive(Debug, thiserror::Error)]
pub enum SwarmError {
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Board \"{0}\" was not found")]
    BoardNotFound(String),
    #[error("Board \"{0}\" already exists")]
    BoardExists(String),
    #[error("Task \"{0}\" was not found")]
    TaskNotFound(String),
    #[error("Task \"{0}\" already exists")]
    TaskExists(String),
    #[error("Invalid ID \"{0}\": use 1..=64 ASCII letters, digits, '-' or '_'")]
    BadId(String),
    #[error("Invalid value: {0}")]
    InvalidValue(String),
    #[error("Task limit reached ({MAX_TASKS} tasks per board)")]
    TooManyTasks,
    #[error("Dependency cycle or unknown dependency: {0}")]
    BadDependency(String),
    #[error("Invalid task transition: {0}")]
    InvalidTransition(String),
    #[error("Board runner is still active; stop it first")]
    RunnerActive,
    #[error("Could not stop the swarm's agents: {0}")]
    StopAgents(String),
}

impl From<crate::AtomicWriteError> for SwarmError {
    fn from(error: crate::AtomicWriteError) -> Self {
        Self::InvalidValue(error.to_string())
    }
}

/// Checks whether `id` is a safe plain identifier (`a-z`, `A-Z`, `0-9`, `-`, `_`).
#[must_use]
pub fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validates a non-empty bounded text field.
pub fn check_text(name: &str, raw: &str) -> Result<String, SwarmError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SwarmError::InvalidValue(format!("{name} cannot be empty")));
    }
    if trimmed.len() > MAX_TEXT {
        return Err(SwarmError::InvalidValue(format!(
            "{name} exceeds {MAX_TEXT} bytes"
        )));
    }
    Ok(trimmed.to_owned())
}

/// Validates an identifier and returns it trimmed.
pub fn check_id(raw: &str) -> Result<String, SwarmError> {
    let trimmed = raw.trim();
    if !id_ok(trimmed) {
        return Err(SwarmError::BadId(raw.to_owned()));
    }
    Ok(trimmed.to_owned())
}

/// Validates a lease duration in seconds.
pub fn check_lease(secs: u64) -> Result<u64, SwarmError> {
    if !(30..=MAX_LEASE_SECS).contains(&secs) {
        return Err(SwarmError::InvalidValue(format!(
            "Lease must be between 30 and {MAX_LEASE_SECS} seconds"
        )));
    }
    Ok(secs)
}

/// Validates a worker pool size.
pub fn check_workers(count: u32) -> Result<u32, SwarmError> {
    if !(1..=MAX_WORKERS).contains(&count) {
        return Err(SwarmError::InvalidValue(format!(
            "Worker count must be between 1 and {MAX_WORKERS}"
        )));
    }
    Ok(count)
}
