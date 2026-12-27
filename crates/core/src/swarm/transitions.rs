//! Task state transitions (settle, block, unblock, escalate) and task threads.
use super::{
    BlockInput, BlockKind, CHANNEL_DECISIONS, CreateTask, EscalateInput, NewEvent, SettleInput,
    SwarmError, Task, TaskMessage, TaskState, UnblockInput, check_id, check_text, events,
    placement::{self, Placement},
    tasks::{create_task_in_tx, get_task_conn},
};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::collections::BTreeMap;

/// Marks a task `done` or `failed`, appending any result note to its thread.
pub fn settle_task(conn: &mut Connection, input: &SettleInput<'_>) -> Result<Task, SwarmError> {
    let actor = check_id(input.actor)?;
    let note = input.note.map(|n| check_text("note", n)).transpose()?;
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = get_task_conn(&tx, input.task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(input.task_key.to_owned()))?;
    if matches!(task.state, TaskState::Done) {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{}\" is already done",
            input.task_key
        )));
    }
    check_claim_owner(&task, &actor)?;
    let place = placement::read(&tx, input.task_key)?;
    placement::check_actor(&place, &task, &actor)?;
    if place.held {
        placement::write(
            &tx,
            input.task_key,
            &Placement {
                held: false,
                ..place
            },
        )?;
    }
    let target = if input.done {
        TaskState::Done
    } else {
        TaskState::Failed
    };
    tx.execute(
        "UPDATE tasks
         SET state = ?1, lease_until = NULL, block_kind = NULL, block_reason = NULL,
             result_note = COALESCE(?2, result_note), updated_at = ?3
         WHERE key = ?4",
        params![target.as_str(), note, now_i, input.task_key],
    )?;
    let body = note
        .clone()
        .unwrap_or_else(|| format!("Marked {}", target.as_str()));
    tx.execute(
        "INSERT INTO messages (task_key, channel, author, body, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![input.task_key, task.channel, actor, body, now_i],
    )?;
    let event_type = if input.done {
        "task_completed"
    } else {
        "task_failed"
    };
    events::record_event(
        &tx,
        &NewEvent {
            event_type,
            channel: &task.channel,
            task_key: Some(input.task_key),
            actor: &actor,
            summary: &format!("\"{}\" {}: {body}", input.task_key, target.as_str()),
        },
    )?;
    let updated = get_task_conn(&tx, input.task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(input.task_key.to_owned()))?;
    tx.commit()?;
    Ok(updated)
}

/// Only the claim holder, the lead, or the owner may settle a claimed task,
/// so a stale worker cannot settle work another worker now holds.
fn check_claim_owner(task: &Task, actor: &str) -> Result<(), SwarmError> {
    match task.claimed_by.as_deref() {
        Some(holder)
            if task.state == TaskState::Claimed
                && holder != actor
                && !matches!(actor, "lead" | "owner") =>
        {
            Err(SwarmError::InvalidTransition(format!(
                "Task \"{}\" is claimed by {holder}, not {actor}",
                task.key
            )))
        }
        _ => Ok(()),
    }
}

/// Blocks a task, releases its worker claim, and posts the question/reason.
pub fn block_task(conn: &mut Connection, input: &BlockInput<'_>) -> Result<Task, SwarmError> {
    block(conn, input, false)
}

/// Pauses a claimed local task: stops it in Blocked with kind `paused` so the
/// runner can stop its worker. Failed, Ready, Blocked and remote tasks are
/// refused; a stale owner click never changes their state.
pub fn pause_task(
    conn: &mut Connection,
    task_key: &str,
    actor: &str,
    reason: &str,
) -> Result<Task, SwarmError> {
    let actor = check_id(actor)?;
    let reason = check_text("pause reason", reason)?;
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = get_task_conn(&tx, task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(task_key.to_owned()))?;
    if task.state != TaskState::Claimed {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{}\" is {}, not claimed; only a claimed task can be paused",
            task_key,
            task.state.as_str()
        )));
    }
    let place = placement::read(&tx, task_key)?;
    if place.run.is_some() {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{task_key}\" runs on a remote agent and cannot be paused"
        )));
    }
    let updated = apply_block(
        &tx,
        BlockWrite {
            task: &task,
            actor: &actor,
            reason: &reason,
            kind: BlockKind::Paused,
            now_i,
        },
    )?;
    tx.commit()?;
    Ok(updated)
}

/// Blocks a task that only the owner can continue: a remote agent may have
/// changed files for it, or its files are on another computer. Its turn is
/// not read again. When the owner unblocks it, it runs on this computer.
pub fn hold_task(conn: &mut Connection, input: &BlockInput<'_>) -> Result<Task, SwarmError> {
    block(conn, input, true)
}

fn block(conn: &mut Connection, input: &BlockInput<'_>, hold: bool) -> Result<Task, SwarmError> {
    let actor = check_id(input.actor)?;
    let reason = check_text("block reason", input.reason)?;
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = get_task_conn(&tx, input.task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(input.task_key.to_owned()))?;
    if matches!(task.state, TaskState::Done) {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{}\" is already done",
            input.task_key
        )));
    }
    let mut place = placement::read(&tx, input.task_key)?;
    if hold {
        // `task` is as the runner saw it, not claimed by another since.
        let mine = task.claimed_by.as_deref() == Some(actor.as_str());
        if !(task.state == TaskState::Ready || task.state == TaskState::Claimed && mine) {
            return Err(SwarmError::InvalidTransition(format!(
                "Task \"{}\" is {}",
                input.task_key,
                task.state.as_str()
            )));
        }
        place.held = true;
        if let Some(run) = &mut place.run {
            run.finished = true;
        }
        placement::write(&tx, input.task_key, &place)?;
    } else {
        check_claim_owner(&task, &actor)?;
        placement::check_actor(&place, &task, &actor)?;
    }
    let updated = apply_block(
        &tx,
        BlockWrite {
            task: &task,
            actor: &actor,
            reason: &reason,
            kind: input.kind,
            now_i,
        },
    )?;
    tx.commit()?;
    Ok(updated)
}

struct BlockWrite<'a> {
    task: &'a Task,
    actor: &'a str,
    reason: &'a str,
    kind: BlockKind,
    now_i: i64,
}

fn apply_block(tx: &Transaction<'_>, write: BlockWrite<'_>) -> Result<Task, SwarmError> {
    let BlockWrite {
        task,
        actor,
        reason,
        kind,
        now_i,
    } = write;
    tx.execute(
        "UPDATE tasks
         SET state = 'blocked', claimed_by = NULL, lease_until = NULL,
             block_kind = ?1, block_reason = ?2, updated_at = ?3
         WHERE key = ?4",
        params![kind.as_str(), reason, now_i, task.key],
    )?;
    tx.execute(
        "INSERT INTO messages (task_key, channel, author, body, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            task.key,
            task.channel,
            actor,
            format!("[{}] {reason}", kind.as_str()),
            now_i
        ],
    )?;
    events::record_event(
        tx,
        &NewEvent {
            event_type: "task_blocked",
            channel: &task.channel,
            task_key: Some(&task.key),
            actor,
            summary: &format!("\"{}\" blocked ({}): {reason}", task.key, kind.as_str()),
        },
    )?;
    get_task_conn(tx, &task.key)?.ok_or_else(|| SwarmError::TaskNotFound(task.key.clone()))
}

/// Unblocks a blocked task (returning it to `ready`), answers a decision, or reopens a failed task.
pub fn unblock_or_reopen(
    conn: &mut Connection,
    input: &UnblockInput<'_>,
) -> Result<Task, SwarmError> {
    let actor = check_id(input.actor)?;
    let answer = input.answer.map(|a| check_text("answer", a)).transpose()?;
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = get_task_conn(&tx, input.task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(input.task_key.to_owned()))?;
    if !matches!(task.state, TaskState::Blocked | TaskState::Failed) {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{}\" is {}, not blocked or failed",
            input.task_key,
            task.state.as_str()
        )));
    }
    let mut place = placement::read(&tx, input.task_key)?;
    placement::check_actor(&place, &task, &actor)?;
    if place.held {
        place.held = false;
        place.local_only = !input.mark_done;
        placement::write(&tx, input.task_key, &place)?;
    }
    let next = if input.mark_done {
        TaskState::Done
    } else {
        TaskState::Ready
    };
    tx.execute(
        "UPDATE tasks
         SET state = ?1, claimed_by = NULL, lease_until = NULL,
             block_kind = NULL, block_reason = NULL,
             result_note = CASE WHEN ?2 THEN COALESCE(?3, result_note) ELSE result_note END,
             updated_at = ?4
         WHERE key = ?5",
        params![
            next.as_str(),
            i64::from(u8::from(input.mark_done)),
            answer,
            now_i,
            input.task_key
        ],
    )?;
    if let Some(text) = &answer {
        tx.execute(
            "INSERT INTO messages (task_key, channel, author, body, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![input.task_key, task.channel, actor, text, now_i],
        )?;
    }
    let event_type = if input.mark_done {
        "decision_answered"
    } else {
        "task_unblocked"
    };
    let summary = answer.as_deref().map_or_else(
        || format!("\"{}\" returned to ready", input.task_key),
        |a| format!("\"{}\": {a}", input.task_key),
    );
    events::record_event(
        &tx,
        &NewEvent {
            event_type,
            channel: &task.channel,
            task_key: Some(input.task_key),
            actor: &actor,
            summary: &summary,
        },
    )?;
    let updated = get_task_conn(&tx, input.task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(input.task_key.to_owned()))?;
    tx.commit()?;
    Ok(updated)
}

/// Escalates a question to the human owner in the `decisions` channel.
pub fn escalate_decision(
    conn: &mut Connection,
    input: &EscalateInput<'_>,
) -> Result<Task, SwarmError> {
    let key = check_id(input.key)?;
    let actor = check_id(input.actor)?;
    let question = check_text("question", input.question)?;
    let raw_brief = match input.recommendation {
        Some(rec) if !rec.trim().is_empty() => {
            format!("{question}\n\nRecommendation: {}", rec.trim())
        }
        _ => question.clone(),
    };
    let brief = check_text("task brief", &raw_brief)?;
    let task_spec = CreateTask {
        key,
        channel: CHANNEL_DECISIONS.to_owned(),
        role: "decision".to_owned(),
        brief,
        labels: BTreeMap::from([("kind".to_owned(), "decision".to_owned())]),
        needs: Vec::new(),
        created_by: actor.clone(),
    };
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = create_task_in_tx(&tx, &task_spec)?;
    let updated = apply_block(
        &tx,
        BlockWrite {
            task: &task,
            actor: &actor,
            reason: &question,
            kind: BlockKind::AwaitingApproval,
            now_i,
        },
    )?;
    tx.commit()?;
    Ok(updated)
}

/// Appends a message to a task thread.
pub fn post_message(
    conn: &mut Connection,
    task_key: &str,
    actor: &str,
    body: &str,
) -> Result<TaskMessage, SwarmError> {
    let actor = check_id(actor)?;
    let body = check_text("message", body)?;
    let now = crate::now();
    let now_i = i64::try_from(now).unwrap_or(0);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = get_task_conn(&tx, task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(task_key.to_owned()))?;
    tx.execute(
        "INSERT INTO messages (task_key, channel, author, body, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![task_key, task.channel, actor, body, now_i],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "UPDATE tasks SET updated_at = ?1 WHERE key = ?2",
        params![now_i, task_key],
    )?;
    events::record_event(
        &tx,
        &NewEvent {
            event_type: "message_posted",
            channel: &task.channel,
            task_key: Some(task_key),
            actor: &actor,
            summary: &format!("{actor} posted in \"{task_key}\""),
        },
    )?;
    tx.commit()?;
    Ok(TaskMessage {
        id,
        task_key: task_key.to_owned(),
        channel: task.channel,
        author: actor,
        body,
        created_at: now,
    })
}

/// Reads all ordered messages in one task's thread.
pub fn read_thread(conn: &Connection, task_key: &str) -> Result<Vec<TaskMessage>, SwarmError> {
    let mut stmt = conn.prepare(
        "SELECT id, task_key, channel, author, body, created_at
         FROM messages WHERE task_key = ?1 ORDER BY id ASC",
    )?;
    let rows = stmt.query_map(params![task_key], |row| {
        let created_at: i64 = row.get(5)?;
        Ok(TaskMessage {
            id: row.get(0)?,
            task_key: row.get(1)?,
            channel: row.get(2)?,
            author: row.get(3)?,
            body: row.get(4)?,
            created_at: u64::try_from(created_at).unwrap_or(0),
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
