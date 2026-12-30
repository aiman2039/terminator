//! Atomic task creation, listing, and dependency checks. Claims and leases
//! live in [`super::claims`].
pub use super::claims::{claim_next, claimable, expire_leases, release_claims, renew_lease};
use super::{
    BlockKind, CreateTask, MAX_TASKS, NewEvent, RuntimeInfo, SwarmError, Task, TaskFilter,
    TaskState, check_id, check_text, events,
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

pub(super) fn create_task_in_tx(
    tx: &Transaction<'_>,
    input: &CreateTask,
) -> Result<Task, SwarmError> {
    let existing = load_existing_deps(tx)?;
    if existing.len().saturating_add(1) > MAX_TASKS {
        return Err(SwarmError::TooManyTasks);
    }
    let validated = validate_batch(std::slice::from_ref(input), &existing)?;
    let item = validated
        .first()
        .ok_or_else(|| SwarmError::TaskNotFound(input.key.clone()))?;
    insert_task_row(tx, item, crate::now())?;
    get_task_conn(tx, &item.key)?.ok_or_else(|| SwarmError::TaskNotFound(item.key.clone()))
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
    if let Some(session) = info.session_id {
        super::sessions::record(conn, session)?;
    }
    Ok(())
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
