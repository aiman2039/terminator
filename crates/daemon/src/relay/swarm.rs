//! Phone relay Swarm operations (`remote-swarm-v1`).
//!
//! Reads require the computer terminal-access switch + device scope `View` or
//! `Control`. Writes (`swarm_decide`, `swarm_post`, `swarm_unblock`,
//! `swarm_stop`) require `Control` scope. Every operation is audited in
//! `relay-audit.log` without logging message or answer text.
use std::path::Path;
use std::sync::Arc;
use terminator_core::remote_relay::Scope;
use terminator_core::swarm::{
    CHANNEL_DECISIONS, Task, TaskFilter, TaskMessage, TaskState, UnblockInput, db, events, tasks,
    transitions,
};
use terminator_relay_proto::app::{PhoneOp, Response, error_code};
use terminator_relay_proto::swarm::{
    MAX_MESSAGES, MAX_TASKS, SwarmBoardDetail, SwarmBoardSummary, SwarmMessage, SwarmTask,
    SwarmThread,
};

use super::audit;
use crate::server::{Shared, relock};

/// Returns `Some(response)` if `op` is a Swarm operation, else `None`.
pub(super) fn handle(
    shared: &Arc<Shared>,
    device: &str,
    terminal_on: bool,
    (id, op): (u64, &PhoneOp),
) -> Option<Response> {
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
        record_audit(shared, device, ("swarm_refused", "", scope.wire()));
        return Some(Response::error(id, error_code::UNSUPPORTED));
    }
    let data = swarm_data_dir(shared);
    Some(dispatch(shared, data, (device, scope), (id, op)))
}

const fn is_swarm_op(op: &PhoneOp) -> bool {
    matches!(
        op,
        PhoneOp::SwarmList
            | PhoneOp::SwarmSnapshot { .. }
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

fn dispatch(
    shared: &Shared,
    data: &Path,
    (device, scope): (&str, Scope),
    (id, op): (u64, &PhoneOp),
) -> Response {
    match op {
        PhoneOp::SwarmList => list_boards(data, id),
        PhoneOp::SwarmSnapshot { board } => board_snapshot(data, board, scope, id),
        PhoneOp::SwarmRead { board, task } => read_thread(data, (board, task), id),
        PhoneOp::SwarmDecide {
            board,
            task,
            answer,
        } => {
            let res = decide_task(data, (board, task), answer, id);
            let detail = format!("task={task} bytes={} ok={}", answer.len(), res.ok);
            record_audit(shared, device, ("swarm_decide", board, &detail));
            res
        }
        PhoneOp::SwarmPost { board, task, text } => {
            let res = post_comment(data, (board, task), text, id);
            let detail = format!("task={task} bytes={} ok={}", text.len(), res.ok);
            record_audit(shared, device, ("swarm_post", board, &detail));
            res
        }
        PhoneOp::SwarmUnblock {
            board,
            task,
            answer,
        } => {
            let res = unblock_task(data, (board, task), answer.as_deref(), id);
            let bytes = answer.as_ref().map_or(0, String::len);
            let detail = format!("task={task} bytes={bytes} ok={}", res.ok);
            record_audit(shared, device, ("swarm_unblock", board, &detail));
            res
        }
        PhoneOp::SwarmStop { board } => {
            let res = stop_board(data, board, id);
            let detail = format!("ok={}", res.ok);
            record_audit(shared, device, ("swarm_stop", board, &detail));
            res
        }
        _ => Response::error(id, error_code::INVALID),
    }
}

fn list_boards(data: &Path, id: u64) -> Response {
    let summaries = db::list_boards(data, None);
    let mut out = Vec::with_capacity(summaries.len());
    for item in summaries.into_iter().take(64) {
        let decisions_waiting = db::board_dir(data, &item.id)
            .ok()
            .and_then(|dir| db::open_db(&dir).ok())
            .and_then(|conn| {
                tasks::list_tasks(
                    &conn,
                    &TaskFilter {
                        channel: Some(CHANNEL_DECISIONS.to_owned()),
                        state: Some(TaskState::Blocked),
                        role: None,
                        label: None,
                    },
                )
                .ok()
            })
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
        });
    }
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
    let tasks: Vec<SwarmTask> = snap
        .tasks
        .into_iter()
        .take(MAX_TASKS)
        .map(to_wire_task)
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
    };
    let mut resp = Response::ok(id);
    resp.swarm_board = Some(Box::new(detail));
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
    let skip = all_msgs.len().saturating_sub(MAX_MESSAGES);
    let messages: Vec<SwarmMessage> = all_msgs
        .into_iter()
        .skip(skip)
        .map(to_wire_message)
        .collect();
    let mut resp = Response::ok(id);
    resp.swarm_thread = Some(Box::new(SwarmThread {
        task: to_wire_task(task),
        messages,
    }));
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

fn stop_board(data: &Path, board: &str, id: u64) -> Response {
    let Ok(dir) = db::board_dir(data, board) else {
        return Response::error(id, error_code::INVALID);
    };
    if !dir.join(terminator_core::swarm::DB_FILE).is_file() {
        return Response::error(id, error_code::NOT_FOUND);
    }
    match events::cancel(&dir) {
        Ok(()) => Response::ok(id),
        Err(_) => Response::error(id, error_code::INVALID),
    }
}

fn to_wire_task(task: Task) -> SwarmTask {
    SwarmTask {
        key: task.key,
        channel: task.channel,
        role: task.role,
        brief: truncate(&task.brief, 1024),
        state: task.state.as_str().to_owned(),
        needs: task.needs,
        claimed_by: task.claimed_by,
        lease_until: task.lease_until,
        block_kind: task.block_kind.map(|k| k.as_str().to_owned()),
        block_reason: task.block_reason.map(|r| truncate(&r, 512)),
        result_note: task.result_note.map(|n| truncate(&n, 512)),
        worktree_name: task.worktree_name,
        session_id: task.session_id,
        created_by: task.created_by,
        updated_at: task.updated_at,
    }
}

fn to_wire_message(msg: TaskMessage) -> SwarmMessage {
    SwarmMessage {
        id: msg.id,
        author: msg.author,
        body: truncate(&msg.body, 2048),
        created_at: msg.created_at,
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminator_core::swarm::{
        BlockInput, BlockKind, BoardConfig, CHANNEL_WORK, CreateTask, DEFAULT_LEASE_SECS,
        EscalateInput,
    };

    fn seed_board(root: &Path) -> Option<std::path::PathBuf> {
        let cfg = BoardConfig {
            id: "swarm-ios".into(),
            name: "Mobile Swarm".into(),
            goal: "Test phone relay".into(),
            project_id: "p1".into(),
            project_path: root.to_path_buf(),
            lead_command: None,
            worker_command: "claude".into(),
            reviewer_command: None,
            max_workers: 2,
            lease_secs: DEFAULT_LEASE_SECS,
            auto_worktree: true,
            lead_session: None,
            created_at: terminator_core::now(),
            ended: false,
        };
        let dir = db::create_board(root, &cfg).ok()?;
        let mut conn = db::open_db(&dir).ok()?;
        let _ = tasks::create_task(
            &mut conn,
            &CreateTask {
                key: "t1".into(),
                channel: CHANNEL_WORK.into(),
                role: "worker".into(),
                brief: "Implement feature".into(),
                labels: Default::default(),
                needs: vec![],
                created_by: "lead".into(),
            },
        );
        let _ = transitions::block_task(
            &mut conn,
            &BlockInput {
                task_key: "t1",
                actor: "worker-1",
                reason: "Need API spec",
                kind: BlockKind::NeedsInput,
            },
        );
        let _ = transitions::escalate_decision(
            &mut conn,
            &EscalateInput {
                key: "ship-now",
                actor: "lead",
                question: "Deploy today?",
                recommendation: Some("Yes"),
            },
        );
        Some(dir)
    }

    #[test]
    fn wire_conversion_and_truncation_respect_bounds() {
        let short = truncate(&"a".repeat(2000), 100);
        assert_eq!(short.chars().count(), 101);
        assert!(short.ends_with('…'));

        let Ok(temp) = tempfile::tempdir() else {
            return;
        };
        let Some(dir) = seed_board(temp.path()) else {
            return;
        };

        let listed = list_boards(temp.path(), 1);
        assert!(listed.ok);
        let boards = listed.swarm_boards.unwrap_or_default();
        assert_eq!(boards.len(), 1);
        assert_eq!(boards.first().map(|b| b.decisions_waiting), Some(1));

        let first = decide_task(temp.path(), ("swarm-ios", "ship-now"), "Ship it", 2);
        assert!(first.ok);
        let second = decide_task(temp.path(), ("swarm-ios", "ship-now"), "Wait", 3);
        assert!(!second.ok);
        assert_eq!(second.error.as_deref(), Some(error_code::STALE));

        assert!(unblock_task(temp.path(), ("swarm-ios", "t1"), Some("Use v2"), 4).ok);
        assert!(post_comment(temp.path(), ("swarm-ios", "t1"), "Looks good", 5).ok);
        assert!(stop_board(temp.path(), "swarm-ios", 6).ok);
        assert!(events::is_cancelled(&dir));
    }
}
