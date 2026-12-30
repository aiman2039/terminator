//! The terminals that a board's runner opened. An interactive agent stays
//! open after its task ends, so the board keeps every terminal until Stop or
//! Remove ends it, also when the runner that opened it is gone.
use super::{SwarmError, TaskFilter, db, events, placement, tasks};
use crate::{Paths, Request, Response, rpc};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS worker_sessions (session_id TEXT PRIMARY KEY);
";

/// Remembers a worker terminal. A task forgets it when it goes back to the
/// queue or gets another worker.
pub(super) fn record(conn: &Connection, session: &str) -> Result<(), SwarmError> {
    conn.execute_batch(SCHEMA)?;
    conn.execute(
        "INSERT OR IGNORE INTO worker_sessions (session_id) VALUES (?1)",
        params![session],
    )?;
    Ok(())
}

/// Every local terminal of this board: the lead and all workers. Boards from
/// before the table have only the last terminal of each task.
pub fn all(conn: &Connection) -> Result<BTreeSet<String>, SwarmError> {
    let mut out: BTreeSet<String> = db::read_config(conn)?.lead_session.into_iter().collect();
    // The session of a remote agent belongs to the user, not to the board.
    let places = placement::read_all(conn)?;
    out.extend(
        tasks::list_tasks(conn, &TaskFilter::default())?
            .into_iter()
            .filter(|task| {
                places
                    .get(&task.key)
                    .is_none_or(|place| place.run.is_none())
            })
            .filter_map(|task| task.session_id),
    );
    let table = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'worker_sessions'",
            [],
            |_| Ok(()),
        )
        .optional()?;
    if table.is_some() {
        let mut stmt = conn.prepare("SELECT session_id FROM worker_sessions")?;
        for row in stmt.query_map([], |row| row.get::<_, String>(0))? {
            out.insert(row?);
        }
    }
    Ok(out)
}

/// Stops every terminal of the board that still runs. Terminal output and
/// worktrees stay.
pub fn stop_all(paths: &Paths, dir: &Path) -> Result<(), SwarmError> {
    let sessions = all(&db::open_db(dir)?)?;
    if sessions.is_empty() {
        return Ok(());
    }
    let failed = |err: &dyn std::fmt::Display| SwarmError::StopAgents(err.to_string());
    let Response::State(state) = rpc(paths, Request::Snapshot).map_err(|e| failed(&e))? else {
        return Err(failed(&"unexpected daemon response"));
    };
    let mut problem = None;
    for found in &state.sessions {
        if found.lifecycle.live()
            && sessions.contains(&found.id)
            && let Err(err) = rpc(
                paths,
                Request::Stop {
                    session: found.id.clone(),
                },
            )
        {
            problem = Some(failed(&err));
        }
    }
    problem.map_or(Ok(()), Err)
}

/// Stops the agents of a board without a live runner. A live runner does
/// this itself after it sees the cancellation; doing it here first would make
/// it record its claimed tasks as failed.
pub fn stop_orphans(paths: &Paths, dir: &Path) -> Result<(), SwarmError> {
    if events::runner_alive(dir) {
        return Ok(());
    }
    stop_all(paths, dir)
}

/// Requests a stop, and ends the agents here when no runner is left to do it.
pub fn stop_board(paths: &Paths, dir: &Path) -> Result<(), SwarmError> {
    events::request_stop(dir)?;
    stop_orphans(paths, dir)
}

/// Ends the agents of a stopped board, then deletes it. The board stays when
/// an agent could not be stopped, because only the board knows its terminals.
pub fn remove_board(paths: &Paths, board_id: &str) -> Result<(), SwarmError> {
    let dir = db::board_dir(&paths.data, board_id)?;
    if events::runner_alive(&dir) {
        return Err(SwarmError::RunnerActive);
    }
    stop_all(paths, &dir)?;
    db::remove_board(&paths.data, board_id)
}
