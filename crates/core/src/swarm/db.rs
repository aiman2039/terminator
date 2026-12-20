//! SQLite storage for a swarm board (`$data/swarms/<id>/board.sqlite`).
use super::{
    BoardConfig, BoardSummary, DB_FILE, SWARM_DIR, SwarmError, TaskState, check_id, check_lease,
    check_text, check_workers, events, id_ok,
};
use rusqlite::{Connection, OptionalExtension, params};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS board_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    board_id TEXT NOT NULL,
    name TEXT NOT NULL,
    goal TEXT NOT NULL,
    project_id TEXT NOT NULL,
    project_path TEXT NOT NULL,
    lead_command TEXT,
    worker_command TEXT NOT NULL,
    reviewer_command TEXT,
    max_workers INTEGER NOT NULL,
    lease_secs INTEGER NOT NULL,
    auto_worktree INTEGER NOT NULL,
    lead_session TEXT,
    created_at INTEGER NOT NULL,
    ended INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS tasks (
    key TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    role TEXT NOT NULL,
    brief TEXT NOT NULL,
    state TEXT NOT NULL,
    labels_json TEXT NOT NULL,
    needs_json TEXT NOT NULL,
    claimed_by TEXT,
    lease_until INTEGER,
    block_kind TEXT,
    block_reason TEXT,
    result_note TEXT,
    worktree_name TEXT,
    worktree_path TEXT,
    session_id TEXT,
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_tasks_channel_state ON tasks(channel, state, created_at);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_key TEXT NOT NULL,
    channel TEXT NOT NULL,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_messages_task ON messages(task_key, id);
CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    event_type TEXT NOT NULL,
    channel TEXT NOT NULL,
    task_key TEXT,
    actor TEXT NOT NULL,
    summary TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
";

/// Root directory of all swarm boards under `$data`.
#[must_use]
pub fn boards_root(data_dir: &Path) -> PathBuf {
    data_dir.join(SWARM_DIR)
}

/// Directory of one named board, checking that `board_id` is safe.
pub fn board_dir(data_dir: &Path, board_id: &str) -> Result<PathBuf, SwarmError> {
    let id = check_id(board_id)?;
    Ok(boards_root(data_dir).join(id))
}

/// Opens an existing board's SQLite database with WAL and busy timeout.
pub fn open_db(dir: &Path) -> Result<Connection, SwarmError> {
    open_db_waiting(dir, Duration::from_secs(5))
}

/// [`open_db`] with a caller-chosen busy timeout, for quick periodic scans
/// that skip a busy board instead of waiting for it.
pub fn open_db_waiting(dir: &Path, busy: Duration) -> Result<Connection, SwarmError> {
    let path = dir.join(DB_FILE);
    if !path.is_file() {
        let name = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        return Err(SwarmError::BoardNotFound(name));
    }
    configure_conn(Connection::open(&path)?, busy)
}

fn configure_conn(conn: Connection, busy: Duration) -> Result<Connection, SwarmError> {
    conn.busy_timeout(busy)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

/// Creates a new board folder and SQLite database for `config`.
pub fn create_board(data_dir: &Path, config: &BoardConfig) -> Result<PathBuf, SwarmError> {
    let id = check_id(&config.id)?;
    let name = check_text("board name", &config.name)?;
    let goal = check_text("goal", &config.goal)?;
    let worker_cmd = check_text("worker command", &config.worker_command)?;
    check_workers(config.max_workers)?;
    check_lease(config.lease_secs)?;

    let dir = boards_root(data_dir).join(&id);
    if dir.join(DB_FILE).exists() {
        return Err(SwarmError::BoardExists(id));
    }
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));

    let db_path = dir.join(DB_FILE);
    let conn = configure_conn(Connection::open(&db_path)?, Duration::from_secs(5))?;
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600));
    conn.execute_batch(SCHEMA)?;

    conn.execute(
        "INSERT INTO board_meta (
            id, board_id, name, goal, project_id, project_path,
            lead_command, worker_command, reviewer_command,
            max_workers, lease_secs, auto_worktree, lead_session,
            created_at, ended
        ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            id,
            name,
            goal,
            config.project_id,
            config.project_path.to_string_lossy().as_ref(),
            config.lead_command,
            worker_cmd,
            config.reviewer_command,
            i64::from(config.max_workers),
            i64::try_from(config.lease_secs).unwrap_or(300),
            i64::from(u8::from(config.auto_worktree)),
            config.lead_session,
            i64::try_from(config.created_at).unwrap_or(0),
            i64::from(u8::from(config.ended)),
        ],
    )?;
    events::record_event(
        &conn,
        &super::NewEvent {
            event_type: "board_created",
            channel: "work",
            task_key: None,
            actor: "owner",
            summary: &format!("Board \"{name}\" created"),
        },
    )?;
    Ok(dir)
}

/// Reads the board metadata from an open connection.
pub fn read_config(conn: &Connection) -> Result<BoardConfig, SwarmError> {
    conn.query_row(
        "SELECT board_id, name, goal, project_id, project_path,
                lead_command, worker_command, reviewer_command,
                max_workers, lease_secs, auto_worktree, lead_session,
                created_at, ended
         FROM board_meta WHERE id = 1",
        [],
        |row| {
            let max_workers: i64 = row.get(8)?;
            let lease_secs: i64 = row.get(9)?;
            let auto_worktree: i64 = row.get(10)?;
            let created_at: i64 = row.get(12)?;
            let ended: i64 = row.get(13)?;
            let project_path: String = row.get(4)?;
            Ok(BoardConfig {
                id: row.get(0)?,
                name: row.get(1)?,
                goal: row.get(2)?,
                project_id: row.get(3)?,
                project_path: PathBuf::from(project_path),
                lead_command: row.get(5)?,
                worker_command: row.get(6)?,
                reviewer_command: row.get(7)?,
                max_workers: u32::try_from(max_workers).unwrap_or(super::DEFAULT_WORKERS),
                lease_secs: u64::try_from(lease_secs).unwrap_or(super::DEFAULT_LEASE_SECS),
                auto_worktree: auto_worktree != 0,
                lead_session: row.get(11)?,
                created_at: u64::try_from(created_at).unwrap_or(0),
                ended: ended != 0,
            })
        },
    )
    .optional()?
    .ok_or_else(|| SwarmError::BoardNotFound("meta".to_owned()))
}

/// Updates the lead session ID recorded in board metadata.
pub fn set_lead_session(conn: &Connection, session_id: &str) -> Result<(), SwarmError> {
    conn.execute(
        "UPDATE board_meta SET lead_session = ?1 WHERE id = 1",
        params![session_id],
    )?;
    Ok(())
}

/// Updates `max_workers` in board metadata.
pub fn set_max_workers(conn: &Connection, max_workers: u32) -> Result<(), SwarmError> {
    check_workers(max_workers)?;
    conn.execute(
        "UPDATE board_meta SET max_workers = ?1 WHERE id = 1",
        params![i64::from(max_workers)],
    )?;
    Ok(())
}

/// Marks a board as ended.
pub fn set_ended(conn: &Connection, ended: bool) -> Result<(), SwarmError> {
    conn.execute(
        "UPDATE board_meta SET ended = ?1 WHERE id = 1",
        params![i64::from(u8::from(ended))],
    )?;
    Ok(())
}

/// Lists all swarm boards under `$data/swarms/`, newest first.
pub fn list_boards(data_dir: &Path, project_filter: Option<&str>) -> Vec<BoardSummary> {
    let root = boards_root(data_dir);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut boards = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !id_ok(name) {
            continue;
        }
        if let Ok(summary) = summarize_board(&dir) {
            let matches = project_filter.is_none_or(|p| {
                summary.project_id == p || summary.project_path.to_string_lossy() == p
            });
            if matches {
                boards.push(summary);
            }
        }
    }
    boards.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    boards
}

/// Board directories with a database, the most recently written first,
/// from file metadata only: no database is opened.
pub fn board_dirs_by_mtime(data_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(boards_root(data_dir)) else {
        return Vec::new();
    };
    let mtime = |path: PathBuf| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| dir.file_name().and_then(|n| n.to_str()).is_some_and(id_ok))
        .filter_map(|dir| {
            let db = dir.join(DB_FILE);
            let wal = dir.join(format!("{DB_FILE}-wal"));
            let at = mtime(db)?.max(mtime(wal).unwrap_or(std::time::UNIX_EPOCH));
            Some((at, dir))
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    dirs.into_iter().map(|(_, dir)| dir).collect()
}

/// Summarizes one board directory.
pub fn summarize_board(dir: &Path) -> Result<BoardSummary, SwarmError> {
    summarize_conn(dir, &open_db(dir)?)
}

/// Summarizes the board in `dir` through an open connection.
pub fn summarize_conn(dir: &Path, conn: &Connection) -> Result<BoardSummary, SwarmError> {
    let config = read_config(conn)?;
    let status = events::runner_status(dir, config.ended);
    let counts = count_states(conn)?;
    Ok(BoardSummary {
        id: config.id,
        name: config.name,
        project_id: config.project_id,
        project_path: config.project_path,
        status,
        ready: counts.0,
        claimed: counts.1,
        blocked: counts.2,
        done: counts.3,
        failed: counts.4,
        created_at: config.created_at,
    })
}

fn count_states(conn: &Connection) -> Result<(usize, usize, usize, usize, usize), SwarmError> {
    let mut stmt = conn.prepare("SELECT state, COUNT(*) FROM tasks GROUP BY state")?;
    let rows = stmt.query_map([], |row| {
        let state: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        Ok((state, usize::try_from(count).unwrap_or(0)))
    })?;
    let mut counts = (0usize, 0usize, 0usize, 0usize, 0usize);
    for row in rows.flatten() {
        match TaskState::parse(&row.0) {
            Ok(TaskState::Ready) => counts.0 = row.1,
            Ok(TaskState::Claimed) => counts.1 = row.1,
            Ok(TaskState::Blocked) => counts.2 = row.1,
            Ok(TaskState::Done) => counts.3 = row.1,
            Ok(TaskState::Failed) => counts.4 = row.1,
            Err(_) => {}
        }
    }
    Ok(counts)
}

/// Deletes a stopped board directory under `$data/swarms/<board_id>`.
pub fn remove_board(data_dir: &Path, board_id: &str) -> Result<(), SwarmError> {
    let dir = board_dir(data_dir, board_id)?;
    if !dir.join(DB_FILE).is_file() {
        return Err(SwarmError::BoardNotFound(board_id.to_owned()));
    }
    if events::runner_alive(&dir) {
        return Err(SwarmError::RunnerActive);
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
