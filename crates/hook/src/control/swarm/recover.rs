//! What a resumed runner does with claims left by an earlier runner.
use std::collections::BTreeSet;
use terminator_core::swarm::{Task, TaskState};

/// Pool worker names are `worker-N`; any other claim holder is an agent
/// outside the runner pool.
pub(super) fn pool_worker_num(actor: &str) -> Option<u64> {
    actor.strip_prefix("worker-")?.parse().ok()
}

/// The first worker number after every `worker-N` and `remote-N` in `actors`.
pub(super) fn next_worker_num<'a>(actors: impl IntoIterator<Item = &'a str>) -> u64 {
    actors
        .into_iter()
        .filter_map(|actor| {
            pool_worker_num(actor).or_else(|| actor.strip_prefix("remote-")?.parse().ok())
        })
        .max()
        .map_or(1, |n| n.saturating_add(1))
}

/// Earlier sessions to stop and claims to return to the queue.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Recovery {
    pub(super) stop: Vec<String>,
    pub(super) release: Vec<String>,
}

/// `live` holds the daemon's live session IDs, `None` when the daemon could
/// not be asked. A pool worker still running in its terminal is stopped and
/// its task released, so only one agent ever works a task. A claim whose
/// terminal is gone is released. Everything else (agents outside the pool,
/// background jobs, an unreachable daemon) waits for its lease to expire.
pub(super) fn plan(tasks: &[Task], live: Option<&BTreeSet<String>>) -> Recovery {
    let mut out = Recovery::default();
    for task in tasks.iter().filter(|t| t.state == TaskState::Claimed) {
        let (Some(sid), Some(live)) = (task.session_id.as_deref(), live) else {
            continue;
        };
        if !live.contains(sid) {
            out.release.push(task.key.clone());
        } else if task
            .claimed_by
            .as_deref()
            .and_then(pool_worker_num)
            .is_some()
        {
            out.stop.push(sid.to_owned());
            out.release.push(task.key.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claimed(key: &str, by: &str, session: Option<&str>) -> Task {
        Task {
            key: key.into(),
            channel: "work".into(),
            role: "worker".into(),
            brief: String::new(),
            state: TaskState::Claimed,
            labels: Default::default(),
            needs: Vec::new(),
            claimed_by: Some(by.into()),
            lease_until: None,
            block_kind: None,
            block_reason: None,
            result_note: None,
            worktree_name: None,
            worktree_path: None,
            session_id: session.map(str::to_owned),
            created_by: "lead".into(),
            created_at: 0,
            updated_at: 0,
            attempts: 1,
        }
    }

    #[test]
    fn live_pool_workers_are_stopped_and_outside_agents_kept() {
        let tasks = [
            claimed("live", "worker-2", Some("s1")),
            claimed("gone", "worker-3", Some("s2")),
            claimed("job", "worker-4", None),
            claimed("helper", "helper", Some("s3")),
            claimed("helper-gone", "helper", Some("s4")),
        ];
        let live = BTreeSet::from(["s1".to_owned(), "s3".to_owned()]);
        assert_eq!(
            plan(&tasks, Some(&live)),
            Recovery {
                stop: vec!["s1".into()],
                release: vec!["live".into(), "gone".into(), "helper-gone".into()],
            }
        );
        assert_eq!(plan(&tasks, None), Recovery::default());
    }

    #[test]
    fn worker_names_continue_after_the_highest_seen() {
        assert_eq!(next_worker_num([]), 1);
        assert_eq!(
            next_worker_num(["lead", "worker-2", "worker-10", "worker-x", "system"]),
            11
        );
        assert_eq!(next_worker_num(["worker-2", "remote-4"]), 5);
    }
}
