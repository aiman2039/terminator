//! Task claims and leases. The claim of a remote agent has no lease end:
//! only its own runner, or the owner, can take the task from it.
use super::placement::{Map, Placement, RemoteAgent, RemoteRun};
use super::tasks::get_task_conn;
use super::{
    ClaimRequest, NewEvent, SwarmError, Task, TaskState, check_id, check_lease, events, placement,
};
use crate::flow::machines::Turn;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};

/// Expires claimed tasks whose leases passed `now`, returning them to `ready`.
pub fn expire_leases(conn: &mut Connection) -> Result<Vec<String>, SwarmError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let expired = expire_leases_tx(&tx, crate::now())?;
    tx.commit()?;
    Ok(expired)
}

/// Returns the named claimed tasks to the queue: claims a runner knows have
/// no agent behind them. A remote agent's claim stays.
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
    let mut rows: Vec<Claim> = stmt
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
    if !rows.is_empty() {
        // The agent may still work, and its files are on its computer.
        let places = placement::read_all(tx)?;
        rows.retain(|(key, ..)| places.get(key).is_none_or(|place| place.run.is_none()));
    }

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

/// Whether [`claim_next`] would find a task for this remote agent now.
pub fn claimable(
    conn: &Connection,
    channel: &str,
    agent: &RemoteAgent,
) -> Result<bool, SwarmError> {
    let map = Map::load(conn)?;
    Ok(map
        .ready(channel)
        .into_iter()
        .any(|task| map.may_take(task, Some(agent))))
}

/// Atomically claims the oldest ready task whose `needs` are all `done` and
/// whose files are on the claimant's computer. A claim for a remote agent
/// also saves its turn, before anything is sent.
pub fn claim_next(conn: &mut Connection, req: &ClaimRequest) -> Result<Option<Task>, SwarmError> {
    let channel = check_id(&req.channel)?;
    let actor = check_id(&req.actor)?;
    let lease = check_lease(req.lease_secs)?;
    let now = crate::now();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    expire_leases_tx(&tx, now)?;

    let map = Map::load(&tx)?;
    let agent = req.remote.as_ref().map(|claim| &claim.agent);
    let chosen = map
        .ready(&channel)
        .into_iter()
        .filter(|task| req.role.as_deref().is_none_or(|role| task.role == role))
        .find(|task| map.may_take(task, agent));
    let Some(task) = chosen else {
        tx.commit()?;
        return Ok(None);
    };

    let now_i = i64::try_from(now).unwrap_or(0);
    // No end: an older helper or a stopped runner must not requeue it.
    let until = agent
        .is_none()
        .then(|| i64::try_from(now.saturating_add(lease)).unwrap_or(i64::MAX));
    let wt_name = req
        .worktree_name
        .as_deref()
        .or(task.worktree_name.as_deref());
    tx.execute(
        "UPDATE tasks
         SET state = 'claimed', claimed_by = ?1, lease_until = ?2,
             worktree_name = ?3, session_id = COALESCE(?4, session_id), updated_at = ?5, attempts = attempts + 1
         WHERE key = ?6",
        params![
            actor,
            until,
            wt_name,
            agent.map(|a| a.worker.target.session.as_str()),
            now_i,
            task.key
        ],
    )?;
    record_place(&tx, (&task.key, &actor), req)?;
    let place = agent.map_or_else(String::new, |a| format!(" on {}", a.worker.name));
    events::record_event(
        &tx,
        &NewEvent {
            event_type: "task_claimed",
            channel: &task.channel,
            task_key: Some(&task.key),
            actor: &actor,
            summary: &format!("{actor} claimed \"{}\"{place}", task.key),
        },
    )?;
    let updated = get_task_conn(&tx, &task.key)?;
    tx.commit()?;
    Ok(updated)
}

fn record_place(
    tx: &Transaction<'_>,
    (key, actor): (&str, &str),
    req: &ClaimRequest,
) -> Result<(), SwarmError> {
    let old = placement::read(tx, key)?;
    if old.run.is_some() && req.remote.is_none() {
        // The earlier session is a remote agent, not this worker.
        tx.execute(
            "UPDATE tasks SET session_id = NULL WHERE key = ?1",
            params![key],
        )?;
    }
    let run = req.remote.as_ref().map(|claim| RemoteRun {
        worker: claim.agent.worker.clone(),
        actor: actor.to_owned(),
        turn: Turn {
            target: claim.agent.worker.target.clone(),
            id: claim.turn.clone(),
            last_report: None,
            unknown: false,
            result: None,
        },
        finished: false,
        commit: String::new(),
        dirty: None,
    });
    placement::write(tx, key, &Placement { run, ..old })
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
    if placement::read(&tx, task_key)?.in_flight() {
        return Err(SwarmError::InvalidTransition(format!(
            "Task \"{task_key}\" runs on another computer; its claim has no end"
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
