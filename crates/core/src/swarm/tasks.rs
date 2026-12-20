//! Atomic task creation, listing, dependency checks, lease expiry, claiming, and renewal.
use super::{
    BlockKind, ClaimRequest, CreateTask, MAX_TASKS, NewEvent, RuntimeInfo, SwarmError, Task,
    TaskFilter, TaskState, check_id, check_lease, check_text, events,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Creates one task atomically, validating dependencies and recording an event.
pub fn create_task(conn: &mut Connection, input: &CreateTask) -> Result<Task, SwarmError> {
    let mut created = create_tasks(conn, std::slice::from_ref(input))?;
    created
        .pop()
        .ok_or_else(|| SwarmError::TaskNotFound(input.key.clone()))
}

/// Creates a batch of tasks atomically (e.g. a Lead's initial plan).
pub fn create_tasks(conn: &mut Connection, inputs: &[CreateTask]) -> Result<Vec<Task>, SwarmError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing = load_existing_deps(&tx)?;
    if existing.len().saturating_add(inputs.len()) > MAX_TASKS {
        return Err(SwarmError::TooManyTasks);
    }
    let validated = validate_batch(inputs, &existing)?;
    let ts = crate::now();
    let mut result = Vec::with_capacity(validated.len());
    for item in &validated {
        insert_task_row(&tx, item, ts)?;
        if let Some(task) = get_task_conn(&tx, &item.key)? {
            result.push(task);
        }
    }
    tx.commit()?;
    Ok(result)
}

fn load_existing_deps(tx: &Transaction<'_>) -> Result<BTreeMap<String, Vec<String>>, SwarmError> {
    let mut stmt = tx.prepare("SELECT key, needs_json FROM tasks")?;
    let rows = stmt.query_map([], |row| {
        let key: String = row.get(0)?;
        let raw: String = row.get(1)?;
        let needs: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
        Ok((key, needs))
    })?;
    let mut map = BTreeMap::new();
    for row in rows {
        let (key, needs) = row?;
        map.insert(key, needs);
    }
    Ok(map)
}

fn validate_batch(
    inputs: &[CreateTask],
    existing: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<CreateTask>, SwarmError> {
    let mut all_deps = existing.clone();
    let mut batch_keys = BTreeSet::new();
    let mut out = Vec::with_capacity(inputs.len());
    for input in inputs {
        let key = check_id(&input.key)?;
        if all_deps.contains_key(&key) || !batch_keys.insert(key.clone()) {
            return Err(SwarmError::TaskExists(key));
        }
        let channel = check_id(&input.channel)?;
        let role = check_id(&input.role)?;
        let brief = check_text("task brief", &input.brief)?;
        let actor = check_id(&input.created_by)?;
        let needs = validate_needs(&key, &input.needs)?;
        all_deps.insert(key.clone(), needs.clone());
        out.push(CreateTask {
            key,
            channel,
            role,
            brief,
            labels: input.labels.clone(),
            needs,
            created_by: actor,
        });
    }
    check_deps_and_cycles(&all_deps)?;
    Ok(out)
}

fn validate_needs(key: &str, raw: &[String]) -> Result<Vec<String>, SwarmError> {
    let mut needs = Vec::with_capacity(raw.len());
    for need in raw {
        let need_id = check_id(need)?;
        if need_id == key {
            return Err(SwarmError::BadDependency(format!(
                "Task \"{key}\" cannot depend on itself"
            )));
        }
        if !needs.contains(&need_id) {
            needs.push(need_id);
        }
    }
    Ok(needs)
}

fn check_deps_and_cycles(deps: &BTreeMap<String, Vec<String>>) -> Result<(), SwarmError> {
    for (key, needs) in deps {
        for need in needs {
            if !deps.contains_key(need) {
                return Err(SwarmError::BadDependency(format!(
                    "Task \"{key}\" depends on unknown task \"{need}\""
                )));
            }
        }
    }
    let mut visited = BTreeSet::new();
    let mut stack = BTreeSet::new();
    for key in deps.keys() {
        if !visited.contains(key) {
            visit_cycle(key, deps, &mut visited, &mut stack)?;
        }
    }
    Ok(())
}

fn visit_cycle(
    node: &str,
    deps: &BTreeMap<String, Vec<String>>,
    visited: &mut BTreeSet<String>,
    stack: &mut BTreeSet<String>,
) -> Result<(), SwarmError> {
    stack.insert(node.to_owned());
    if let Some(needs) = deps.get(node) {
        for next in needs {
            if stack.contains(next) {
                return Err(SwarmError::BadDependency(format!(
                    "Cycle detected involving \"{node}\" -> \"{next}\""
                )));
            }
            if !visited.contains(next) {
                visit_cycle(next, deps, visited, stack)?;
            }
        }
    }
    stack.remove(node);
    visited.insert(node.to_owned());
    Ok(())
}

fn insert_task_row(tx: &Transaction<'_>, item: &CreateTask, ts: u64) -> Result<(), SwarmError> {
    let labels_json = serde_json::to_string(&item.labels).unwrap_or_else(|_| "{}".to_owned());
    let needs_json = serde_json::to_string(&item.needs).unwrap_or_else(|_| "[]".to_owned());
    let ts_i = i64::try_from(ts).unwrap_or(0);
    tx.execute(
        "INSERT INTO tasks (
            key, channel, role, brief, state, labels_json, needs_json,
            created_by, created_at, updated_at, attempts
        ) VALUES (?1, ?2, ?3, ?4, 'ready', ?5, ?6, ?7, ?8, ?8, 0)",
        params![
            item.key,
            item.channel,
            item.role,
            item.brief,
            labels_json,
            needs_json,
            item.created_by,
            ts_i,
        ],
    )?;
    tx.execute(
        "INSERT INTO messages (task_key, channel, author, body, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![item.key, item.channel, item.created_by, item.brief, ts_i],
    )?;
    events::record_event(
        tx,
        &NewEvent {
            event_type: "task_created",
            channel: &item.channel,
            task_key: Some(&item.key),
            actor: &item.created_by,
            summary: &format!("Task \"{}\" created ({})", item.key, item.role),
        },
    )?;
    Ok(())
}

/// Expires claimed tasks whose leases passed `now`, returning them to `ready`.
pub fn expire_leases(conn: &mut Connection) -> Result<Vec<String>, SwarmError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let expired = expire_leases_tx(&tx, crate::now())?;
    tx.commit()?;
    Ok(expired)
}

/// Returns the named claimed tasks to the queue: claims a runner knows have
/// no agent behind them.
pub fn release_claims(conn: &mut Connection, keys: &[String]) -> Result<Vec<String>, SwarmError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let released = return_claims_tx(&tx, Pick::Keys(keys), "Swarm runner stopped")?;
    tx.commit()?;
    Ok(released)
}

fn expire_leases_tx(tx: &Transaction<'_>, now: u64) -> Result<Vec<String>, SwarmError> {
    return_claims_tx(tx, Pick::LeaseEndedBy(now), "Lease expired")
}

/// Which claimed tasks go back to `ready`.
enum Pick<'a> {
    LeaseEndedBy(u64),
    Keys(&'a [String]),
}

fn return_claims_tx(
    tx: &Transaction<'_>,
    pick: Pick<'_>,
    why: &str,
) -> Result<Vec<String>, SwarmError> {
    let now = crate::now();
    let now_i = i64::try_from(now).unwrap_or(i64::MAX);
    let mut stmt = tx.prepare(
        "SELECT key, channel, claimed_by, lease_until FROM tasks WHERE state = 'claimed'",
    )?;
    type Claim = (String, String, Option<String>, Option<i64>);
    let rows: Vec<Claim> = stmt
        .query_map([], |row| -> rusqlite::Result<Claim> {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .filter(|row| match (&pick, row) {
            (_, Err(_)) => true,
            (Pick::Keys(keys), Ok((key, ..))) => keys.contains(key),
            (Pick::LeaseEndedBy(cutoff), Ok((.., until))) => {
                until.is_some_and(|u| u <= i64::try_from(*cutoff).unwrap_or(i64::MAX))
            }
        })
        .collect::<Result<_, _>>()?;
    drop(stmt);

    let mut expired = Vec::with_capacity(rows.len());
    for (key, channel, prev_actor, _) in rows {
        tx.execute(
            "UPDATE tasks
             SET state = 'ready', claimed_by = NULL, lease_until = NULL,
                 session_id = NULL, updated_at = ?1
             WHERE key = ?2",
            params![now_i, key],
        )?;
        let who = prev_actor.as_deref().unwrap_or("worker");
        let note = format!("{why} for {who}; task returned to queue");
        tx.execute(
            "INSERT INTO messages (task_key, channel, author, body, created_at)
             VALUES (?1, ?2, 'system', ?3, ?4)",
            params![key, channel, note, now_i],
        )?;
        events::record_event(
            tx,
            &NewEvent {
                event_type: "task_expired",
                channel: &channel,
                task_key: Some(&key),
                actor: "system",
                summary: &note,
            },
        )?;
        expired.push(key);
    }
    Ok(expired)
}

/// Atomically claims the oldest ready task whose `needs` are all `done`.
pub fn claim_next(conn: &mut Connection, req: &ClaimRequest) -> Result<Option<Task>, SwarmError> {
    let channel = check_id(&req.channel)?;
    let actor = check_id(&req.actor)?;
    let lease = check_lease(req.lease_secs)?;
    let now = crate::now();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    expire_leases_tx(&tx, now)?;

    let done_keys = load_done_keys(&tx)?;
    let candidates = load_ready_candidates(&tx, &channel, req.role.as_deref())?;
    let chosen = candidates
        .into_iter()
        .find(|task| task.needs.iter().all(|need| done_keys.contains(need)));

    let Some(task) = chosen else {
        tx.commit()?;
        return Ok(None);
    };

    let lease_until = now.saturating_add(lease);
    let now_i = i64::try_from(now).unwrap_or(0);
    let until_i = i64::try_from(lease_until).unwrap_or(i64::MAX);
    let wt_name = req
        .worktree_name
        .as_deref()
        .or(task.worktree_name.as_deref());
    tx.execute(
        "UPDATE tasks
         SET state = 'claimed', claimed_by = ?1, lease_until = ?2,
             worktree_name = ?3, updated_at = ?4, attempts = attempts + 1
         WHERE key = ?5",
        params![actor, until_i, wt_name, now_i, task.key],
    )?;
    events::record_event(
        &tx,
        &NewEvent {
            event_type: "task_claimed",
            channel: &task.channel,
            task_key: Some(&task.key),
            actor: &actor,
            summary: &format!("{actor} claimed \"{}\"", task.key),
        },
    )?;
    let updated = get_task_conn(&tx, &task.key)?;
    tx.commit()?;
    Ok(updated)
}

fn load_done_keys(tx: &Transaction<'_>) -> Result<BTreeSet<String>, SwarmError> {
    let mut stmt = tx.prepare("SELECT key FROM tasks WHERE state = 'done'")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut done = BTreeSet::new();
    for row in rows {
        done.insert(row?);
    }
    Ok(done)
}

fn load_ready_candidates(
    tx: &Transaction<'_>,
    channel: &str,
    role: Option<&str>,
) -> Result<Vec<Task>, SwarmError> {
    let mut stmt = tx.prepare(
        "SELECT key, channel, role, brief, state, labels_json, needs_json,
                claimed_by, lease_until, block_kind, block_reason, result_note,
                worktree_name, worktree_path, session_id, created_by,
                created_at, updated_at, attempts
         FROM tasks
         WHERE channel = ?1 AND state = 'ready'
         ORDER BY created_at ASC, key ASC",
    )?;
    let rows = stmt.query_map(params![channel], row_to_task)?;
    let mut out = Vec::new();
    for row in rows {
        let task = row?;
        if role.is_none_or(|wanted| task.role == wanted) {
            out.push(task);
        }
    }
    Ok(out)
}

/// Attaches runtime session ID and worktree info to a claimed task.
pub fn attach_runtime(conn: &Connection, info: &RuntimeInfo<'_>) -> Result<(), SwarmError> {
    let now_i = i64::try_from(crate::now()).unwrap_or(0);
    let wt_str = info.worktree_path.map(|p| p.to_string_lossy().into_owned());
    let updated = conn.execute(
        "UPDATE tasks
         SET session_id = COALESCE(?1, session_id),
             worktree_name = COALESCE(?2, worktree_name),
             worktree_path = COALESCE(?3, worktree_path),
             updated_at = ?4
         WHERE key = ?5",
        params![
            info.session_id,
            info.worktree_name,
            wt_str,
            now_i,
            info.task_key
        ],
    )?;
    if updated == 0 {
        return Err(SwarmError::TaskNotFound(info.task_key.to_owned()));
    }
    Ok(())
}

/// Extends the lease of a claimed task.
pub fn renew_lease(
    conn: &mut Connection,
    task_key: &str,
    actor: &str,
    lease_secs: u64,
) -> Result<Task, SwarmError> {
    let actor = check_id(actor)?;
    let lease = check_lease(lease_secs)?;
    let now = crate::now();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = get_task_conn(&tx, task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(task_key.to_owned()))?;
    if task.state != TaskState::Claimed {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{task_key}\" is {}, not claimed",
            task.state.as_str()
        )));
    }
    if task.claimed_by.as_deref() != Some(actor.as_str()) {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{task_key}\" is claimed by another actor"
        )));
    }
    let until = i64::try_from(now.saturating_add(lease)).unwrap_or(i64::MAX);
    let now_i = i64::try_from(now).unwrap_or(0);
    tx.execute(
        "UPDATE tasks SET lease_until = ?1, updated_at = ?2 WHERE key = ?3",
        params![until, now_i, task_key],
    )?;
    let refreshed = get_task_conn(&tx, task_key)?
        .ok_or_else(|| SwarmError::TaskNotFound(task_key.to_owned()))?;
    tx.commit()?;
    Ok(refreshed)
}

/// Lists tasks matching `filter`, ordered by creation time.
pub fn list_tasks(conn: &Connection, filter: &TaskFilter) -> Result<Vec<Task>, SwarmError> {
    let mut stmt = conn.prepare(
        "SELECT key, channel, role, brief, state, labels_json, needs_json,
                claimed_by, lease_until, block_kind, block_reason, result_note,
                worktree_name, worktree_path, session_id, created_by,
                created_at, updated_at, attempts
         FROM tasks ORDER BY created_at ASC, key ASC",
    )?;
    let rows = stmt.query_map([], row_to_task)?;
    let mut out = Vec::new();
    for row in rows {
        let task = row?;
        if matches_filter(&task, filter) {
            out.push(task);
        }
    }
    Ok(out)
}

fn matches_filter(task: &Task, filter: &TaskFilter) -> bool {
    if filter.channel.as_deref().is_some_and(|c| task.channel != c) {
        return false;
    }
    if filter.state.is_some_and(|s| task.state != s) {
        return false;
    }
    if filter.role.as_deref().is_some_and(|r| task.role != r) {
        return false;
    }
    if let Some((k, v)) = &filter.label
        && task.labels.get(k).map(String::as_str) != Some(v.as_str())
    {
        return false;
    }
    true
}

/// Reads one task by key.
pub fn get_task(conn: &Connection, key: &str) -> Result<Task, SwarmError> {
    get_task_conn(conn, key)?.ok_or_else(|| SwarmError::TaskNotFound(key.to_owned()))
}

pub(super) fn get_task_conn(conn: &Connection, key: &str) -> Result<Option<Task>, SwarmError> {
    conn.query_row(
        "SELECT key, channel, role, brief, state, labels_json, needs_json,
                claimed_by, lease_until, block_kind, block_reason, result_note,
                worktree_name, worktree_path, session_id, created_by,
                created_at, updated_at, attempts
         FROM tasks WHERE key = ?1",
        params![key],
        row_to_task,
    )
    .optional()
    .map_err(SwarmError::from)
}

fn row_to_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<Task> {
    let state_str: String = row.get(4)?;
    let labels_raw: String = row.get(5)?;
    let needs_raw: String = row.get(6)?;
    let lease_until: Option<i64> = row.get(8)?;
    let block_kind: Option<String> = row.get(9)?;
    let wt_path: Option<String> = row.get(13)?;
    let created_at: i64 = row.get(16)?;
    let updated_at: i64 = row.get(17)?;
    let attempts: i64 = row.get(18)?;
    Ok(Task {
        key: row.get(0)?,
        channel: row.get(1)?,
        role: row.get(2)?,
        brief: row.get(3)?,
        state: TaskState::parse(&state_str).unwrap_or(TaskState::Ready),
        labels: serde_json::from_str(&labels_raw).unwrap_or_default(),
        needs: serde_json::from_str(&needs_raw).unwrap_or_default(),
        claimed_by: row.get(7)?,
        lease_until: lease_until.and_then(|v| u64::try_from(v).ok()),
        block_kind: block_kind.and_then(|s| BlockKind::parse(&s).ok()),
        block_reason: row.get(10)?,
        result_note: row.get(11)?,
        worktree_name: row.get(12)?,
        worktree_path: wt_path.map(PathBuf::from),
        session_id: row.get(14)?,
        created_by: row.get(15)?,
        created_at: u64::try_from(created_at).unwrap_or(0),
        updated_at: u64::try_from(updated_at).unwrap_or(0),
        attempts: u32::try_from(attempts).unwrap_or(0),
    })
}
