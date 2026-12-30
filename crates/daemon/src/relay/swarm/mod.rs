//! Phone relay Swarm operations (`remote-swarm-v1`).
//!
//! Reads (`swarm_list`, `swarm_snapshot`, `swarm_changes`, `swarm_read`)
//! require the computer terminal-access switch + device scope `View` or
//! `Control`. Writes (`swarm_decide`, `swarm_post`, `swarm_unblock`,
//! `swarm_stop`) require `Control` scope and a fresh device signature
//! (`auth`). Every operation is audited in `relay-audit.log` without logging
//! message or answer text.
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminator_core::remote_relay::Scope;
use terminator_core::swarm::{
    CHANNEL_DECISIONS, TaskFilter, TaskState, UnblockInput, db, events, sessions, tasks,
    transitions,
};
use terminator_relay_proto::app::{PhoneOp, Response, error_code};
use terminator_relay_proto::swarm::{
    MAX_MESSAGES, MAX_TASKS, SwarmBoardDetail, SwarmBoardSummary, SwarmChanges, SwarmMessage,
    SwarmTask, SwarmThread,
};
use wire::{fit_messages, fit_tasks, revision, to_wire_message, to_wire_task, truncate};

use super::audit;

mod auth;
mod wire;
use crate::server::{Shared, relock};
pub(crate) use auth::{Counters, WriteCaller};

/// Returns `Some(response)` if `op` is a Swarm operation, else `None`.
pub(super) fn handle(
    shared: &Arc<Shared>,
    (caller, counters): (WriteCaller<'_>, &mut Counters),
    terminal_on: bool,
    (id, op): (u64, &PhoneOp),
) -> Option<Response> {
    let device = caller.device;
    if !is_swarm_op(op) {
        return None;
    }
    let scope = relock(&shared.remote_relay.store).scope(device);
    let needed = if is_write_op(op) {
        Scope::Control
    } else {
        Scope::View
    };
    if !terminal_on || scope < needed {
        refuse(shared, device, scope.wire());
        return Some(Response::error(id, error_code::UNSUPPORTED));
    }
    if auth::check(shared, caller, op, counters).is_err() {
        refuse(shared, device, error_code::AUTH);
        return Some(Response::error(id, error_code::AUTH));
    }
    let data = swarm_data_dir(shared);
    Some(dispatch(shared, data, (device, scope), (id, op)))
}

const fn is_swarm_op(op: &PhoneOp) -> bool {
    matches!(
        op,
        PhoneOp::SwarmList
            | PhoneOp::SwarmSnapshot { .. }
            | PhoneOp::SwarmChanges { .. }
            | PhoneOp::SwarmRead { .. }
            | PhoneOp::SwarmDecide { .. }
            | PhoneOp::SwarmPost { .. }
            | PhoneOp::SwarmUnblock { .. }
            | PhoneOp::SwarmStop { .. }
    )
}

const fn is_write_op(op: &PhoneOp) -> bool {
    matches!(
        op,
        PhoneOp::SwarmDecide { .. }
            | PhoneOp::SwarmPost { .. }
            | PhoneOp::SwarmUnblock { .. }
            | PhoneOp::SwarmStop { .. }
    )
}

fn swarm_data_dir(shared: &Shared) -> &Path {
    shared
        .catalog_paths
        .as_ref()
        .map_or(&shared.paths.data, |paths| &paths.data)
}

fn record_audit(shared: &Shared, device: &str, (event, board, detail): (&str, &str, &str)) {
    relock(&shared.remote_relay.audit).record(audit::entry(device, event, board, detail));
}

fn refuse(shared: &Shared, device: &str, code: &str) {
    relock(&shared.remote_relay.audit).refuse(audit::entry(device, "swarm_refused", "", code));
}

fn dispatch(
    shared: &Shared,
    data: &Path,
    (device, scope): (&str, Scope),
    (id, op): (u64, &PhoneOp),
) -> Response {
    match op {
        PhoneOp::SwarmList => list_boards(data, id),
        PhoneOp::SwarmSnapshot { board } => board_snapshot(data, board, scope, id),
        PhoneOp::SwarmChanges { board, since } => board_changes(data, board, *since, id),
        PhoneOp::SwarmRead { board, task } => read_thread(data, (board, task), id),
        PhoneOp::SwarmDecide {
            board,
            task,
            answer,
            ..
        } => {
            let res = decide_task(data, (board, task), answer, id);
            let detail = format!("task={task} bytes={} ok={}", answer.len(), res.ok);
            record_audit(shared, device, ("swarm_decide", board, &detail));
            res
        }
        PhoneOp::SwarmPost {
            board, task, text, ..
        } => {
            let res = post_comment(data, (board, task), text, id);
            let detail = format!("task={task} bytes={} ok={}", text.len(), res.ok);
            record_audit(shared, device, ("swarm_post", board, &detail));
            res
        }
        PhoneOp::SwarmUnblock {
            board,
            task,
            answer,
            ..
        } => {
            let res = unblock_task(data, (board, task), answer.as_deref(), id);
            let bytes = answer.as_ref().map_or(0, String::len);
            let detail = format!("task={task} bytes={bytes} ok={}", res.ok);
            record_audit(shared, device, ("swarm_unblock", board, &detail));
            res
        }
        PhoneOp::SwarmStop { board, .. } => {
            let res = stop_board(data, board, id);
            if res.ok {
                stop_orphans(shared, data, board);
            }
            let detail = format!("ok={}", res.ok);
            record_audit(shared, device, ("swarm_stop", board, &detail));
            res
        }
        _ => Response::error(id, error_code::INVALID),
    }
}

/// Boards in one `swarm_list` answer: the ones that changed last.
const LIST_BOARDS: usize = 64;
/// `swarm_list` runs on the relay worker: it skips a board that stays busy,
/// and it stops opening boards after `LIST_TOTAL`, so a locked database
/// cannot hold up other phones.
const LIST_BUSY: Duration = Duration::from_millis(100);
const LIST_TOTAL: Duration = Duration::from_secs(1);

fn list_boards(data: &Path, id: u64) -> Response {
    let started = Instant::now();
    let mut out = Vec::new();
    for dir in db::board_dirs_by_mtime(data).into_iter().take(LIST_BOARDS) {
        if started.elapsed() >= LIST_TOTAL {
            break;
        }
        let Ok(conn) = db::open_db_waiting(&dir, LIST_BUSY) else {
            continue;
        };
        let Ok(item) = db::summarize_conn(&dir, &conn) else {
            continue;
        };
        let decisions_waiting = tasks::list_tasks(
            &conn,
            &TaskFilter {
                channel: Some(CHANNEL_DECISIONS.to_owned()),
                state: Some(TaskState::Blocked),
                role: None,
                label: None,
            },
        )
        .map_or(0, |v| v.len());
        out.push(SwarmBoardSummary {
            id: item.id,
            name: item.name,
            project_id: item.project_id,
            status: item.status.label().to_owned(),
            ready: item.ready,
            claimed: item.claimed,
            blocked: item.blocked,
            done: item.done,
            failed: item.failed,
            decisions_waiting,
            created_at: item.created_at,
            total: item
                .ready
                .saturating_add(item.claimed)
                .saturating_add(item.blocked)
                .saturating_add(item.done)
                .saturating_add(item.failed),
        });
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut resp = Response::ok(id);
    resp.swarm_boards = Some(out);
    resp
}

fn board_snapshot(data: &Path, board: &str, scope: Scope, id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    let Ok(snap) = events::snapshot(&dir) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let revision = revision(&snap.tasks);
    let messages = snap.messages;
    let tasks: Vec<SwarmTask> = snap
        .tasks
        .into_iter()
        .take(MAX_TASKS)
        .map(|task| {
            let thread = messages.get(&task.key).map(Vec::as_slice);
            to_wire_task(task, thread)
        })
        .collect();
    let detail = SwarmBoardDetail {
        id: snap.config.id,
        name: snap.config.name,
        goal: truncate(&snap.config.goal, 2048),
        project_id: snap.config.project_id,
        status: snap.status.label().to_owned(),
        max_workers: snap.config.max_workers,
        auto_worktree: snap.config.auto_worktree,
        lead_session: snap.config.lead_session,
        scope: scope.wire().to_owned(),
        tasks,
        revision,
        truncated: false,
    };
    let mut resp = Response::ok(id);
    resp.swarm_board = Some(Box::new(detail));
    if fit_tasks(&mut resp)
        && let Some(board) = resp.swarm_board.as_deref_mut()
    {
        board.truncated = true;
    }
    resp
}

/// Tasks with `updated_at > since` (newest kept when more than `MAX_TASKS`).
fn board_changes(data: &Path, board: &str, since: u64, id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    if !dir.join(terminator_core::swarm::DB_FILE).is_file() {
        return Response::error(id, error_code::NOT_FOUND);
    }
    let Ok(conn) = db::open_db(&dir) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let (Ok(config), Ok(all)) = (
        db::read_config(&conn),
        tasks::list_tasks(&conn, &TaskFilter::default()),
    ) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let revision = revision(&all);
    let total = all.len();
    let mut changed: Vec<_> = all.into_iter().filter(|t| t.updated_at > since).collect();
    let truncated = changed.len() > MAX_TASKS;
    // Newest first, so a reply cut to fit one frame keeps the newest.
    changed.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    changed.truncate(MAX_TASKS);
    let tasks = changed
        .into_iter()
        .map(|task| {
            let thread = transitions::read_thread(&conn, &task.key).ok();
            to_wire_task(task, thread.as_deref())
        })
        .collect();
    let mut resp = Response::ok(id);
    resp.swarm_changes = Some(Box::new(SwarmChanges {
        board: config.id,
        status: events::runner_status(&dir, config.ended).label().to_owned(),
        revision,
        total,
        tasks,
        truncated,
    }));
    if fit_tasks(&mut resp)
        && let Some(changes) = resp.swarm_changes.as_deref_mut()
    {
        changes.truncated = true;
    }
    resp
}

fn read_thread(data: &Path, (board, task_key): (&str, &str), id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    let Ok(conn) = db::open_db(&dir) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let Ok(task) = tasks::get_task(&conn, task_key) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let Ok(all_msgs) = transitions::read_thread(&conn, task_key) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let wire_task = to_wire_task(task, Some(&all_msgs));
    let skip = all_msgs.len().saturating_sub(MAX_MESSAGES);
    let messages: Vec<SwarmMessage> = all_msgs
        .into_iter()
        .skip(skip)
        .map(to_wire_message)
        .collect();
    let mut resp = Response::ok(id);
    resp.swarm_thread = Some(Box::new(SwarmThread {
        task: wire_task,
        messages,
    }));
    fit_messages(&mut resp);
    resp
}

fn decide_task(data: &Path, (board, task_key): (&str, &str), answer: &str, id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let Ok(task) = tasks::get_task(&conn, task_key) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    if task.channel != CHANNEL_DECISIONS || task.state != TaskState::Blocked {
        return Response::error(id, error_code::STALE);
    }
    match transitions::unblock_or_reopen(
        &mut conn,
        &UnblockInput {
            task_key,
            actor: "owner",
            answer: Some(answer),
            mark_done: true,
        },
    ) {
        Ok(_) => Response::ok(id),
        Err(_) => Response::error(id, error_code::STALE),
    }
}

fn post_comment(data: &Path, (board, task_key): (&str, &str), text: &str, id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    match transitions::post_message(&mut conn, task_key, "owner", text) {
        Ok(_) => Response::ok(id),
        Err(_) => Response::error(id, error_code::NOT_FOUND),
    }
}

fn unblock_task(
    data: &Path,
    (board, task_key): (&str, &str),
    answer: Option<&str>,
    id: u64,
) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    let Ok(task) = tasks::get_task(&conn, task_key) else {
        return Response::error(id, error_code::NOT_FOUND);
    };
    if task.state != TaskState::Blocked {
        return Response::error(id, error_code::STALE);
    }
    match transitions::unblock_or_reopen(
        &mut conn,
        &UnblockInput {
            task_key,
            actor: "owner",
            answer,
            mark_done: false,
        },
    ) {
        Ok(_) => Response::ok(id),
        Err(_) => Response::error(id, error_code::STALE),
    }
}

/// Ends the agents of a board whose runner is gone, off the relay worker:
/// each stop is a request to this daemon.
fn stop_orphans(shared: &Shared, data: &Path, board: &str) {
    let Ok(dir) = db::board_dir(data, board) else {
        return;
    };
    let paths = shared
        .catalog_paths
        .as_ref()
        .unwrap_or(&shared.paths)
        .clone();
    std::thread::spawn(move || {
        if let Err(err) = sessions::stop_orphans(&paths, &dir) {
            crate::console::Console::err(format_args!("Swarm stop: {err}"));
        }
    });
}

fn stop_board(data: &Path, board: &str, id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    if !dir.join(terminator_core::swarm::DB_FILE).is_file() {
        return Response::error(id, error_code::NOT_FOUND);
    }
    match events::request_stop_best_effort(&dir, LIST_BUSY) {
        Ok(()) => Response::ok(id),
        Err(_) => Response::error(id, error_code::INVALID),
    }
}

#[cfg(test)]
mod tests;
