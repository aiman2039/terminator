use super::{
    BlockInput, BlockKind, BoardConfig, CHANNEL_DECISIONS, CHANNEL_WORK, ClaimRequest, CreateTask,
    DEFAULT_LEASE_SECS, EscalateInput, EventQuery, RunnerStatus, RuntimeInfo, SettleInput,
    SwarmError, TaskFilter, TaskState, UnblockInput, db, events, sessions, tasks, transitions,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(super) fn sample_config(id: &str) -> BoardConfig {
    BoardConfig {
        id: id.to_owned(),
        name: "Test Swarm".to_owned(),
        goal: "Ship a tested feature".to_owned(),
        project_id: "proj-1".to_owned(),
        project_path: PathBuf::from("/tmp/repo"),
        lead_command: Some("claude".to_owned()),
        worker_command: "claude".to_owned(),
        reviewer_command: None,
        max_workers: 3,
        lease_secs: DEFAULT_LEASE_SECS,
        auto_worktree: true,
        lead_session: None,
        created_at: crate::now(),
        ended: false,
    }
}

pub(super) fn task_input(key: &str, role: &str, needs: &[&str]) -> CreateTask {
    CreateTask {
        key: key.to_owned(),
        channel: CHANNEL_WORK.to_owned(),
        role: role.to_owned(),
        brief: format!("Do {key}"),
        labels: BTreeMap::new(),
        needs: needs.iter().map(|s| (*s).to_owned()).collect(),
        created_by: "lead".to_owned(),
    }
}

#[test]
fn dependencies_gate_claims_and_prevent_double_claim() {
    let temp = tempfile::tempdir().ok();
    let Some(temp) = temp else { return };
    let dir = db::create_board(temp.path(), &sample_config("swarm-deps")).ok();
    let Some(dir) = dir else { return };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };

    let batch = vec![
        task_input("build", "worker", &[]),
        task_input("review", "reviewer", &["build"]),
    ];
    assert!(tasks::create_tasks(&mut conn, &batch).is_ok());

    let review_claim = tasks::claim_next(
        &mut conn,
        &ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: Some("reviewer".to_owned()),
            actor: "reviewer-1".to_owned(),
            lease_secs: 60,
            worktree_name: None,
            remote: None,
        },
    )
    .ok()
    .flatten();
    assert!(review_claim.is_none());

    let first = tasks::claim_next(
        &mut conn,
        &ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: Some("worker".to_owned()),
            actor: "worker-1".to_owned(),
            lease_secs: 60,
            worktree_name: Some("swarm-build".to_owned()),
            remote: None,
        },
    )
    .ok()
    .flatten();
    assert_eq!(first.as_ref().map(|t| t.key.as_str()), Some("build"));

    let second = tasks::claim_next(
        &mut conn,
        &ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: Some("worker".to_owned()),
            actor: "worker-2".to_owned(),
            lease_secs: 60,
            worktree_name: None,
            remote: None,
        },
    )
    .ok()
    .flatten();
    assert!(second.is_none());

    assert!(
        transitions::settle_task(
            &mut conn,
            &SettleInput {
                task_key: "build",
                done: true,
                actor: "worker-1",
                note: Some("tests pass"),
            },
        )
        .is_ok()
    );
    let review_claim = tasks::claim_next(
        &mut conn,
        &ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: Some("reviewer".to_owned()),
            actor: "reviewer-1".to_owned(),
            lease_secs: 60,
            worktree_name: None,
            remote: None,
        },
    )
    .ok()
    .flatten();
    assert_eq!(
        review_claim.as_ref().map(|t| t.key.as_str()),
        Some("review")
    );
}

#[test]
fn expired_lease_returns_task_to_queue() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-lease")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    assert!(tasks::create_task(&mut conn, &task_input("t1", "worker", &[])).is_ok());
    let claimed = tasks::claim_next(
        &mut conn,
        &ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: None,
            actor: "worker-1".to_owned(),
            lease_secs: 60,
            worktree_name: None,
            remote: None,
        },
    )
    .ok()
    .flatten();
    assert!(claimed.is_some());

    let _ = conn.execute("UPDATE tasks SET lease_until = 1 WHERE key = 't1'", []);
    let expired = tasks::expire_leases(&mut conn).ok().unwrap_or_default();
    assert_eq!(expired, vec!["t1".to_owned()]);

    let task = tasks::get_task(&conn, "t1").ok();
    assert_eq!(task.as_ref().map(|t| t.state), Some(TaskState::Ready));
    assert_eq!(task.as_ref().and_then(|t| t.claimed_by.as_deref()), None);
}

#[test]
fn stopped_runner_releases_live_claims() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-release")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    assert!(tasks::create_task(&mut conn, &task_input("t1", "worker", &[])).is_ok());
    assert!(tasks::create_task(&mut conn, &task_input("t2", "worker", &[])).is_ok());
    let req = ClaimRequest {
        channel: CHANNEL_WORK.to_owned(),
        role: None,
        actor: "worker-1".to_owned(),
        lease_secs: 600,
        worktree_name: None,
        remote: None,
    };
    assert!(tasks::claim_next(&mut conn, &req).ok().flatten().is_some());

    // The lease is still valid, so expiry leaves it alone.
    assert!(tasks::expire_leases(&mut conn).is_ok_and(|v| v.is_empty()));
    // An agent outside the runner pool holds t2; only named claims go back.
    let other = ClaimRequest {
        actor: "helper".to_owned(),
        ..req
    };
    assert!(
        tasks::claim_next(&mut conn, &other)
            .ok()
            .flatten()
            .is_some()
    );
    let keys = ["t1".to_owned(), "t3".to_owned()];
    let released = tasks::release_claims(&mut conn, &keys)
        .ok()
        .unwrap_or_default();
    assert_eq!(released, vec!["t1".to_owned()]);
    let task = tasks::get_task(&conn, "t1").ok();
    assert_eq!(task.as_ref().map(|t| t.state), Some(TaskState::Ready));
    assert_eq!(task.as_ref().and_then(|t| t.claimed_by.as_deref()), None);
    assert_eq!(
        tasks::get_task(&conn, "t2").ok().map(|t| t.state),
        Some(TaskState::Claimed)
    );
}

#[test]
fn runner_status_reports_stopped_immediately_on_cancel() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-cancel-status")) else {
        return;
    };
    let Ok(lock) = events::hold_runner(&dir) else {
        return;
    };
    assert_eq!(events::runner_status(&dir, false), RunnerStatus::Running);
    assert!(events::cancel(&dir).is_ok());
    assert_eq!(events::runner_status(&dir, false), RunnerStatus::Stopped);
    // With the lock still held, request_stop leaves ended to the live runner.
    assert!(events::request_stop(&dir).is_ok());
    let while_held = db::open_db(&dir).ok().map(|conn| {
        let ended = db::read_config(&conn).is_ok_and(|config| config.ended);
        let stops = events::recent_events(&conn, 10)
            .ok()
            .unwrap_or_default()
            .iter()
            .filter(|e| e.event_type == "swarm_stopped")
            .count();
        (ended, stops)
    });
    assert_eq!(while_held, Some((false, 0)));
    drop(lock);
    assert_eq!(events::runner_status(&dir, false), RunnerStatus::RunnerGone);
}

#[test]
fn mark_ended_records_one_stopped_event() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-mark-ended")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    assert!(matches!(events::mark_ended(&mut conn), Ok(true)));
    assert!(db::read_config(&conn).is_ok_and(|config| config.ended));
    assert!(matches!(events::mark_ended(&mut conn), Ok(false)));
    let stops = events::recent_events(&conn, 20)
        .ok()
        .unwrap_or_default()
        .iter()
        .filter(|e| e.event_type == "swarm_stopped")
        .count();
    assert_eq!(stops, 1);
}

#[test]
fn request_stop_marks_ended_when_no_runner_is_alive() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-request-stop")) else {
        return;
    };
    assert!(events::request_stop(&dir).is_ok());
    let Ok(conn) = db::open_db(&dir) else {
        return;
    };
    let config = db::read_config(&conn).ok();
    assert!(config.is_some_and(|c| c.ended));
    let stops = events::recent_events(&conn, 10)
        .ok()
        .unwrap_or_default()
        .iter()
        .filter(|e| e.event_type == "swarm_stopped")
        .count();
    assert_eq!(stops, 1);
    drop(conn);

    // A second stop keeps the ended board and its event log unchanged.
    assert!(events::request_stop(&dir).is_ok());
    let Ok(conn) = db::open_db(&dir) else {
        return;
    };
    let stops = events::recent_events(&conn, 10)
        .ok()
        .unwrap_or_default()
        .iter()
        .filter(|e| e.event_type == "swarm_stopped")
        .count();
    assert_eq!(stops, 1);
}

#[test]
fn only_the_claim_holder_lead_or_owner_settles_a_claimed_task() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-settle")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    for key in ["a", "b"] {
        assert!(tasks::create_task(&mut conn, &task_input(key, "worker", &[])).is_ok());
        let req = ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: None,
            actor: "worker-2".to_owned(),
            lease_secs: 600,
            worktree_name: None,
            remote: None,
        };
        assert!(tasks::claim_next(&mut conn, &req).ok().flatten().is_some());
    }
    let settle = |conn: &mut rusqlite::Connection, key: &str, actor: &str| {
        transitions::settle_task(
            conn,
            &SettleInput {
                task_key: key,
                done: true,
                actor,
                note: None,
            },
        )
    };
    // A stale worker from an earlier runner cannot settle the new claim.
    let stale = settle(&mut conn, "a", "worker-1").err();
    assert!(matches!(stale, Some(SwarmError::InvalidTransition(_))));
    assert!(tasks::renew_lease(&mut conn, "a", "worker-1", 60).is_err());
    assert!(settle(&mut conn, "a", "worker-2").is_ok());
    assert!(settle(&mut conn, "b", "owner").is_ok());
}

#[test]
fn block_unblock_escalate_and_cursor_events_work() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-events")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    assert!(tasks::create_task(&mut conn, &task_input("api", "worker", &[])).is_ok());
    let cursor0 = events::latest_cursor(&conn).ok().unwrap_or(0);

    let blocked = transitions::block_task(
        &mut conn,
        &BlockInput {
            task_key: "api",
            actor: "worker-1",
            reason: "Use REST or GraphQL?",
            kind: BlockKind::NeedsInput,
        },
    )
    .ok();
    assert_eq!(blocked.as_ref().map(|t| t.state), Some(TaskState::Blocked));

    let unblocked = transitions::unblock_or_reopen(
        &mut conn,
        &UnblockInput {
            task_key: "api",
            actor: "lead",
            answer: Some("Use REST"),
            mark_done: false,
        },
    )
    .ok();
    assert_eq!(unblocked.as_ref().map(|t| t.state), Some(TaskState::Ready));

    let dec = transitions::escalate_decision(
        &mut conn,
        &EscalateInput {
            key: "ship-limit",
            actor: "lead",
            question: "Allow 100 or 500 rpm?",
            recommendation: Some("100 rpm"),
        },
    )
    .ok();
    assert_eq!(
        dec.as_ref().map(|t| t.channel.as_str()),
        Some(CHANNEL_DECISIONS)
    );
    assert_eq!(dec.as_ref().map(|t| t.state), Some(TaskState::Blocked));

    let evs = events::events_after(
        &conn,
        &EventQuery {
            cursor: cursor0,
            channel: None,
            types: &[],
            limit: 20,
        },
    )
    .ok()
    .unwrap_or_default();
    let types: Vec<&str> = evs.iter().map(|e| e.event_type.as_str()).collect();
    assert!(types.contains(&"task_blocked"));
    assert!(types.contains(&"task_unblocked"));

    let snap = events::snapshot(&dir).ok();
    assert!(snap.is_some());
    assert_eq!(
        snap.as_ref().map(|s| s.status),
        Some(RunnerStatus::RunnerGone)
    );
    let thread = transitions::read_thread(&conn, "api")
        .ok()
        .unwrap_or_default();
    assert!(thread.len() >= 3);
}

#[test]
fn cycles_and_unknown_needs_are_rejected() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-cycle")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };

    let cyclic = vec![
        task_input("a", "worker", &["b"]),
        task_input("b", "worker", &["a"]),
    ];
    let err = tasks::create_tasks(&mut conn, &cyclic).err();
    assert!(matches!(err, Some(SwarmError::BadDependency(_))));

    let missing = vec![task_input("c", "worker", &["ghost"])];
    let err2 = tasks::create_tasks(&mut conn, &missing).err();
    assert!(matches!(err2, Some(SwarmError::BadDependency(_))));
    assert!(tasks::list_tasks(&conn, &TaskFilter::default()).is_ok_and(|list| list.is_empty()));
}

#[test]
fn stale_worker_cannot_block_another_workers_claim() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-block-owner")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    assert!(tasks::create_task(&mut conn, &task_input("a", "worker", &[])).is_ok());
    let req = ClaimRequest {
        channel: CHANNEL_WORK.to_owned(),
        role: None,
        actor: "worker-2".to_owned(),
        lease_secs: 600,
        worktree_name: None,
        remote: None,
    };
    assert!(tasks::claim_next(&mut conn, &req).ok().flatten().is_some());

    let stale = transitions::block_task(
        &mut conn,
        &BlockInput {
            task_key: "a",
            actor: "worker-1",
            reason: "stale question",
            kind: BlockKind::NeedsInput,
        },
    )
    .err();
    assert!(matches!(stale, Some(SwarmError::InvalidTransition(_))));
    let task = tasks::get_task(&conn, "a").ok();
    assert_eq!(task.as_ref().map(|t| t.state), Some(TaskState::Claimed));
    assert_eq!(
        task.as_ref().and_then(|t| t.claimed_by.as_deref()),
        Some("worker-2")
    );
    assert!(
        transitions::block_task(
            &mut conn,
            &BlockInput {
                task_key: "a",
                actor: "worker-2",
                reason: "need clarification",
                kind: BlockKind::NeedsInput,
            },
        )
        .is_ok()
    );
}

#[test]
fn escalate_decision_rejects_empty_question_without_dangling_task() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-escalate-atomic")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };

    let err = transitions::escalate_decision(
        &mut conn,
        &EscalateInput {
            key: "blank-q",
            actor: "lead",
            question: "   \n\t  ",
            recommendation: Some("do it anyway"),
        },
    )
    .err();
    assert!(matches!(err, Some(SwarmError::InvalidValue(_))));
    assert!(tasks::list_tasks(&conn, &TaskFilter::default()).is_ok_and(|list| list.is_empty()));
}

#[test]
fn paused_block_kind_round_trips() {
    assert_eq!(BlockKind::Paused.as_str(), "paused");
    assert_eq!(BlockKind::parse("paused").unwrap(), BlockKind::Paused);
}

#[test]
fn pause_task_only_accepts_a_claimed_local_task() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Ok(dir) = db::create_board(temp.path(), &sample_config("swarm-pause")) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    assert!(tasks::create_task(&mut conn, &task_input("a", "worker", &[])).is_ok());
    assert!(transitions::pause_task(&mut conn, "a", "owner", "Paused by owner").is_err());
    let req = ClaimRequest {
        channel: CHANNEL_WORK.to_owned(),
        role: None,
        actor: "worker-1".to_owned(),
        lease_secs: 60,
        worktree_name: None,
        remote: None,
    };
    assert!(tasks::claim_next(&mut conn, &req).ok().flatten().is_some());
    let paused = transitions::pause_task(&mut conn, "a", "owner", "Paused by owner");
    assert_eq!(
        paused.as_ref().ok().map(|t| t.state),
        Some(TaskState::Blocked)
    );
    assert_eq!(
        paused.as_ref().ok().and_then(|t| t.block_kind),
        Some(BlockKind::Paused)
    );
    assert!(transitions::pause_task(&mut conn, "a", "owner", "again").is_err());
}

#[test]
fn board_keeps_the_terminals_of_settled_and_requeued_tasks() {
    let temp = tempfile::tempdir().unwrap();
    let dir = db::create_board(temp.path(), &sample_config("swarm-sessions")).unwrap();
    let mut conn = db::open_db(&dir).unwrap();
    // A board without worker terminals, as before the table existed.
    assert!(sessions::all(&conn).unwrap().is_empty());
    db::set_lead_session(&conn, "lead-term").unwrap();
    tasks::create_task(&mut conn, &task_input("t1", "worker", &[])).unwrap();
    for (actor, session) in [("worker-1", "s1"), ("worker-2", "s2")] {
        let req = ClaimRequest {
            channel: CHANNEL_WORK.to_owned(),
            role: None,
            actor: actor.to_owned(),
            lease_secs: 600,
            worktree_name: None,
            remote: None,
        };
        tasks::claim_next(&mut conn, &req).unwrap().unwrap();
        let info = RuntimeInfo {
            task_key: "t1",
            session_id: Some(session),
            worktree_name: None,
            worktree_path: None,
        };
        tasks::attach_runtime(&conn, &info).unwrap();
        if session == "s1" {
            tasks::release_claims(&mut conn, &["t1".to_owned()]).unwrap();
        }
    }
    let settle = SettleInput {
        task_key: "t1",
        done: true,
        actor: "worker-2",
        note: None,
    };
    transitions::settle_task(&mut conn, &settle).unwrap();
    let kept: Vec<String> = sessions::all(&conn).unwrap().into_iter().collect();
    assert_eq!(kept, ["lead-term", "s1", "s2"]);
}
