//! Cursor-based board events, runner lock/control files, and full board snapshots.
use super::{
    BoardEvent, BoardSnapshot, CANCEL_FILE, CHANNEL_WORK, EventQuery, LIMIT_FILE, MAX_WORKERS,
    NewEvent, RUNNER_LOCK, RunnerStatus, SwarmError, TaskFilter, check_workers, db, placement,
    tasks, transitions,
};
use fs2::FileExt;
use rusqlite::{Connection, TransactionBehavior, params};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::time::{Duration, Instant};

/// Event a runner records when the lead agent could not be started.
pub const LEAD_FAILED: &str = "lead_failed";

/// How long `hold_runner` retries a lock held by a status probe.
const HOLD_RETRY: Duration = Duration::from_millis(500);

/// Records one event in the ordered board event log.
pub fn record_event(conn: &Connection, ev: &NewEvent<'_>) -> Result<i64, SwarmError> {
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    conn.execute(
        "INSERT INTO events (event_type, channel, task_key, actor, summary, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            ev.event_type,
            ev.channel,
            ev.task_key,
            ev.actor,
            ev.summary,
            now_i
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Returns the latest event cursor (`0` when empty).
pub fn latest_cursor(conn: &Connection) -> Result<i64, SwarmError> {
    let seq: Option<i64> = conn.query_row("SELECT MAX(seq) FROM events", [], |r| r.get(0))?;
    Ok(seq.unwrap_or(0))
}

/// Returns events strictly after `query.cursor`, filtered by channel and types.
pub fn events_after(
    conn: &Connection,
    query: &EventQuery<'_>,
) -> Result<Vec<BoardEvent>, SwarmError> {
    let mut stmt = conn.prepare(
        "SELECT seq, event_type, channel, task_key, actor, summary, created_at
         FROM events WHERE seq > ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map(params![query.cursor], |row| {
        let created_at: i64 = row.get(6)?;
        Ok(BoardEvent {
            seq: row.get(0)?,
            event_type: row.get(1)?,
            channel: row.get(2)?,
            task_key: row.get(3)?,
            actor: row.get(4)?,
            summary: row.get(5)?,
            created_at: u64::try_from(created_at).unwrap_or(0),
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let ev = row?;
        if query.channel.is_some_and(|c| ev.channel != c) {
            continue;
        }
        if !query.types.is_empty() && !query.types.iter().any(|t| t == &ev.event_type) {
            continue;
        }
        out.push(ev);
        if out.len() >= query.limit {
            break;
        }
    }
    Ok(out)
}

/// Every actor name the board has seen: event actors, message authors, and
/// current claim holders. A resumed runner reads it to keep names unique.
pub fn actor_names(conn: &Connection) -> Result<Vec<String>, SwarmError> {
    let mut stmt = conn.prepare(
        "SELECT actor FROM events UNION SELECT author FROM messages
         UNION SELECT claimed_by FROM tasks WHERE claimed_by IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(SwarmError::from)
}

/// Reads the newest `limit` events in chronological order.
pub fn recent_events(conn: &Connection, limit: usize) -> Result<Vec<BoardEvent>, SwarmError> {
    let limit_i = i64::try_from(limit).unwrap_or(50);
    let mut stmt = conn.prepare(
        "SELECT seq, event_type, channel, task_key, actor, summary, created_at
         FROM events ORDER BY seq DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit_i], |row| {
        let created_at: i64 = row.get(6)?;
        Ok(BoardEvent {
            seq: row.get(0)?,
            event_type: row.get(1)?,
            channel: row.get(2)?,
            task_key: row.get(3)?,
            actor: row.get(4)?,
            summary: row.get(5)?,
            created_at: u64::try_from(created_at).unwrap_or(0),
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    out.reverse();
    Ok(out)
}

/// Builds a complete read-only snapshot of one board directory.
pub fn snapshot(dir: &Path) -> Result<BoardSnapshot, SwarmError> {
    let conn = db::open_db(dir)?;
    let config = db::read_config(&conn)?;
    let status = runner_status(dir, config.ended);
    let cursor = latest_cursor(&conn)?;
    let task_list = tasks::list_tasks(&conn, &TaskFilter::default())?;
    let mut messages = BTreeMap::new();
    for task in &task_list {
        messages.insert(
            task.key.clone(),
            transitions::read_thread(&conn, &task.key)?,
        );
    }
    let recent = recent_events(&conn, 40)?;
    Ok(BoardSnapshot {
        dir: dir.to_path_buf(),
        config,
        status,
        cursor,
        tasks: task_list,
        messages,
        recent_events: recent,
        placements: placement::read_all(&conn)?,
        remote_workers: placement::workers(&conn)?,
    })
}

/// Acquires the exclusive lock for the live swarm runner. `runner_alive`
/// probes take the same lock for a moment, so a held lock is retried for
/// up to [`HOLD_RETRY`] before the board counts as running.
pub fn hold_runner(dir: &Path) -> Result<File, SwarmError> {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(RUNNER_LOCK))?;
    let begin = Instant::now();
    loop {
        match file.try_lock_exclusive() {
            Ok(()) => return Ok(file),
            Err(_) if begin.elapsed() < HOLD_RETRY => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => return Err(err.into()),
        }
    }
}

/// True when a swarm runner currently holds `runner.lock`.
#[must_use]
pub fn runner_alive(dir: &Path) -> bool {
    let Ok(file) = OpenOptions::new().write(true).open(dir.join(RUNNER_LOCK)) else {
        return false;
    };
    if file.try_lock_exclusive().is_ok() {
        let _ = file.unlock();
        return false;
    }
    true
}

/// Computes runner status from `ended` flag, cancel marker, and live lock probe.
#[must_use]
pub fn runner_status(dir: &Path, ended: bool) -> RunnerStatus {
    if ended {
        RunnerStatus::Stopped
    } else if runner_alive(dir) {
        if is_cancelled(dir) {
            RunnerStatus::Stopped
        } else {
            RunnerStatus::Running
        }
    } else {
        RunnerStatus::RunnerGone
    }
}

/// Requests cancellation of a live swarm runner.
pub fn cancel(dir: &Path) -> Result<(), SwarmError> {
    crate::atomic_write(&dir.join(CANCEL_FILE), b"cancel")?;
    Ok(())
}

/// Marks the board ended once and records one `swarm_stopped` event in the
/// same transaction. Returns `false` when the board was already ended.
pub fn mark_ended(conn: &mut Connection) -> Result<bool, SwarmError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = tx.execute(
        "UPDATE board_meta SET ended = 1 WHERE id = 1 AND ended = 0",
        [],
    )?;
    if changed == 0 {
        tx.commit()?;
        return Ok(false);
    }
    record_event(
        &tx,
        &NewEvent {
            event_type: "swarm_stopped",
            channel: CHANNEL_WORK,
            task_key: None,
            actor: "system",
            summary: "Swarm runner stopped",
        },
    )?;
    tx.commit()?;
    Ok(true)
}

/// Tries a non-blocking exclusive lock on `runner.lock`. Returns `None` while
/// a live runner or resume holds it.
fn try_runner_lock(dir: &Path) -> Result<Option<File>, SwarmError> {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(RUNNER_LOCK))?;
    if file.try_lock_exclusive().is_ok() {
        Ok(Some(file))
    } else {
        Ok(None)
    }
}

/// Requests cancellation and marks the board ended when no runner holds the lock.
pub fn request_stop(dir: &Path) -> Result<(), SwarmError> {
    cancel(dir)?;
    let Some(lock) = try_runner_lock(dir)? else {
        return Ok(());
    };
    let mut conn = db::open_db(dir)?;
    mark_ended(&mut conn)?;
    let _ = lock.unlock();
    Ok(())
}

/// Best-effort [`request_stop`] for the relay worker: writes the cancel marker,
/// then marks the board ended only when no runner holds the lock and the
/// database can be opened within `busy`.
pub fn request_stop_best_effort(dir: &Path, busy: Duration) -> Result<(), SwarmError> {
    cancel(dir)?;
    let Some(lock) = try_runner_lock(dir)? else {
        return Ok(());
    };
    if let Ok(mut conn) = db::open_db_waiting(dir, busy) {
        let _ = mark_ended(&mut conn);
    }
    let _ = lock.unlock();
    Ok(())
}

/// Withdraws a cancellation so a stopped board can run again.
pub fn clear_cancel(dir: &Path) -> Result<(), SwarmError> {
    match std::fs::remove_file(dir.join(CANCEL_FILE)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// True when cancellation was requested for `dir`.
#[must_use]
pub fn is_cancelled(dir: &Path) -> bool {
    dir.join(CANCEL_FILE).exists()
}

/// Writes a live worker pool limit override (`1..=MAX_WORKERS`).
pub fn set_pool_limit(dir: &Path, limit: u32) -> Result<(), SwarmError> {
    check_workers(limit)?;
    crate::atomic_write(&dir.join(LIMIT_FILE), limit.to_string().as_bytes())?;
    Ok(())
}

/// Reads the live worker pool limit override if present and valid.
#[must_use]
pub fn read_pool_limit(dir: &Path) -> Option<u32> {
    let raw = std::fs::read_to_string(dir.join(LIMIT_FILE)).ok()?;
    raw.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (1..=MAX_WORKERS).contains(n))
}
