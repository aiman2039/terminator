use super::*;
use terminator_core::swarm::{
    BlockInput, BlockKind, BoardConfig, CHANNEL_WORK, CreateTask, DEFAULT_LEASE_SECS, EscalateInput,
};
use terminator_relay_proto::app::DaemonMessage;
use terminator_relay_proto::session::MAX_PLAINTEXT;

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
fn a_locked_board_does_not_hold_up_the_list() {
    let temp = tempfile::tempdir().unwrap();
    let dir = seed_board(temp.path()).unwrap();
    let locked = db::open_db(&dir).unwrap();
    let mut config = db::read_config(&locked).unwrap();
    config.id = "swarm-two".into();
    db::create_board(temp.path(), &config).unwrap();
    locked
        .execute_batch(
            "PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; UPDATE tasks SET brief = brief;",
        )
        .unwrap();
    let started = Instant::now();
    let boards = list_boards(temp.path(), 1).swarm_boards.unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    let ids: Vec<&str> = boards.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["swarm-two"], "only the busy board is left out");
    drop(locked);
    let boards = list_boards(temp.path(), 1).swarm_boards.unwrap();
    assert_eq!(boards.len(), 2);
}

#[test]
fn stop_board_reports_stopped_while_runner_lock_is_held() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    let Ok(lock) = events::hold_runner(&dir) else {
        return;
    };
    assert!(stop_board(temp.path(), "swarm-ios", 1).ok);
    let listed = list_boards(temp.path(), 2).swarm_boards.unwrap_or_default();
    assert_eq!(listed.first().map(|b| b.status.as_str()), Some("stopped"));
    let snapshot = board_snapshot(temp.path(), "swarm-ios", Scope::View, 3);
    assert_eq!(
        snapshot.swarm_board.as_deref().map(|b| b.status.as_str()),
        Some("stopped")
    );
    let changed = ok_changes(board_changes(temp.path(), "swarm-ios", 0, 4));
    assert_eq!(changed.status, "stopped");
    let ended = db::open_db(&dir)
        .ok()
        .and_then(|conn| db::read_config(&conn).ok())
        .is_some_and(|config| config.ended);
    assert!(!ended);
    drop(lock);
}

#[test]
fn stop_board_does_not_block_on_a_locked_database() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    let Ok(locked) = db::open_db(&dir) else {
        return;
    };
    if locked
        .execute_batch(
            "PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; UPDATE tasks SET brief = brief;",
        )
        .is_err()
    {
        return;
    }
    let started = Instant::now();
    assert!(stop_board(temp.path(), "swarm-ios", 1).ok);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(events::is_cancelled(&dir));
    drop(locked);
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
    let listed = list_boards(temp.path(), 7).swarm_boards.unwrap_or_default();
    assert_eq!(listed.first().map(|b| b.status.as_str()), Some("stopped"));
    let snapshot = board_snapshot(temp.path(), "swarm-ios", Scope::View, 8);
    assert_eq!(
        snapshot.swarm_board.as_deref().map(|b| b.status.as_str()),
        Some("stopped")
    );
    let changes = ok_changes(board_changes(temp.path(), "swarm-ios", 0, 9));
    assert_eq!(changes.status, "stopped");
}

fn ok_changes(resp: Response) -> SwarmChanges {
    assert!(resp.ok, "{:?}", resp.error);
    resp.swarm_changes
        .map(|c| *c)
        .unwrap_or_else(|| SwarmChanges {
            board: String::new(),
            status: String::new(),
            revision: 0,
            total: 0,
            tasks: Vec::new(),
            truncated: false,
        })
}

#[test]
fn snapshot_and_list_carry_progress_activity_and_hints() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    if let Ok(mut conn) = db::open_db(&dir) {
        let _ =
            transitions::post_message(&mut conn, "t1", "worker-1", "Plan:\n  read\u{202e} spec");
    }
    let listed = list_boards(temp.path(), 1).swarm_boards.unwrap_or_default();
    assert_eq!(listed.first().map(|b| b.total), Some(2));

    let snap = board_snapshot(temp.path(), "swarm-ios", Scope::View, 2);
    let detail = snap.swarm_board.map(|b| *b);
    let tasks = detail.as_ref().map(|d| d.tasks.clone()).unwrap_or_default();
    let revision = detail.as_ref().map_or(0, |d| d.revision);
    assert!(revision > 0);
    assert_eq!(Some(revision), tasks.iter().map(|t| t.updated_at).max());
    let t1 = tasks.iter().find(|t| t.key == "t1");
    assert_eq!(
        t1.and_then(|t| t.activity.as_deref()),
        Some("Plan: read spec")
    );
    let decision = tasks.iter().find(|t| t.key == "ship-now");
    assert_eq!(
        decision.and_then(|t| t.recommendation.as_deref()),
        Some("Yes")
    );
    // The escalation's own block message is the latest non-system message.
    assert_eq!(
        decision.and_then(|t| t.activity.as_deref()),
        Some("[awaiting_approval] Deploy today?")
    );

    let thread = read_thread(temp.path(), ("swarm-ios", "t1"), 3).swarm_thread;
    assert_eq!(
        thread.and_then(|t| t.task.activity),
        Some("Plan: read spec".to_owned())
    );
}

#[test]
fn decision_options_parse_only_from_blocked_tasks() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    let _ = transitions::escalate_decision(
        &mut conn,
        &EscalateInput {
            key: "limit",
            actor: "lead",
            question: "Rate limit? Options: 100 rpm | 500 rpm | none",
            recommendation: Some("100 rpm"),
        },
    );
    let snap = board_snapshot(temp.path(), "swarm-ios", Scope::Control, 1);
    let tasks = snap.swarm_board.map(|b| b.tasks).unwrap_or_default();
    let limit = tasks.iter().find(|t| t.key == "limit");
    assert_eq!(
        limit.map(|t| t.options.clone()),
        Some(vec!["100 rpm".into(), "500 rpm".into(), "none".into()])
    );
    assert_eq!(
        limit.and_then(|t| t.recommendation.as_deref()),
        Some("100 rpm")
    );
    assert!(decide_task(temp.path(), ("swarm-ios", "limit"), "100 rpm", 2).ok);
    let thread = read_thread(temp.path(), ("swarm-ios", "limit"), 3).swarm_thread;
    let task = thread.map(|t| t.task);
    assert_eq!(task.as_ref().map(|t| t.state.as_str()), Some("done"));
    assert_eq!(
        task.as_ref().and_then(|t| t.result_note.as_deref()),
        Some("100 rpm")
    );
    assert!(task.is_some_and(|t| t.options.is_empty() && t.recommendation.is_none()));
}

#[test]
fn changes_return_only_newer_tasks_and_the_revision() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    let all = ok_changes(board_changes(temp.path(), "swarm-ios", 0, 1));
    assert_eq!(all.board, "swarm-ios");
    assert_eq!((all.total, all.tasks.len(), all.truncated), (2, 2, false));
    assert!(all.revision > 0);

    let none = ok_changes(board_changes(temp.path(), "swarm-ios", all.revision, 2));
    assert_eq!(none.tasks.len(), 0);
    assert_eq!((none.revision, none.total), (all.revision, 2));

    // Backdate t1 so only the later post shows up as a change.
    if let Ok(conn) = db::open_db(&dir) {
        let _ = conn.execute("UPDATE tasks SET updated_at = 10", []);
    }
    let old = ok_changes(board_changes(temp.path(), "swarm-ios", 10, 3));
    assert_eq!(old.tasks.len(), 0);
    assert_eq!(old.revision, 10);
    assert!(post_comment(temp.path(), ("swarm-ios", "t1"), "Use v2 spec", 4).ok);
    let fresh = ok_changes(board_changes(temp.path(), "swarm-ios", 10, 5));
    assert_eq!(fresh.tasks.len(), 1);
    assert_eq!(fresh.tasks.first().map(|t| t.key.as_str()), Some("t1"));
    assert_eq!(
        fresh.tasks.first().and_then(|t| t.activity.as_deref()),
        Some("Use v2 spec")
    );
    assert!(fresh.revision > 10);

    let missing = board_changes(temp.path(), "nope", 0, 6);
    assert_eq!(missing.error.as_deref(), Some(error_code::NOT_FOUND));
    let bad = board_changes(temp.path(), "../x", 0, 7);
    assert_eq!(bad.error.as_deref(), Some(error_code::INVALID));
}

#[test]
fn snapshot_and_changes_fit_one_relay_frame() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    let wide = "\"é\u{202E}".repeat(4_000);
    let batch: Vec<CreateTask> = (2..MAX_TASKS)
        .map(|index| CreateTask {
            key: format!("{index:0>64}"),
            channel: CHANNEL_WORK.into(),
            role: "worker".into(),
            brief: wide.clone(),
            labels: Default::default(),
            needs: vec![],
            created_by: "lead".into(),
        })
        .collect();
    assert!(tasks::create_tasks(&mut conn, &batch).is_ok());
    let fits = |resp: &Response| {
        let bytes = DaemonMessage::Response(resp.clone()).encode().unwrap();
        assert!(bytes.len() <= MAX_PLAINTEXT, "{} bytes", bytes.len());
    };

    let snapshot = board_snapshot(temp.path(), "swarm-ios", Scope::View, 1);
    fits(&snapshot);
    let board = snapshot.swarm_board.unwrap();
    assert!(board.truncated);
    assert!(!board.tasks.is_empty() && board.tasks.len() < MAX_TASKS);

    let changes = board_changes(temp.path(), "swarm-ios", 0, 2);
    fits(&changes);
    let changes = ok_changes(changes);
    assert!(changes.truncated);
    assert_eq!(changes.total, MAX_TASKS);
    assert!(!changes.tasks.is_empty() && changes.tasks.len() < MAX_TASKS);
}

#[test]
fn a_long_thread_fits_one_relay_frame_and_keeps_the_newest() {
    let Ok(temp) = tempfile::tempdir() else {
        return;
    };
    let Some(dir) = seed_board(temp.path()) else {
        return;
    };
    let Ok(mut conn) = db::open_db(&dir) else {
        return;
    };
    let wide = "\"é\u{202E}".repeat(700);
    for index in 0..MAX_MESSAGES {
        let body = format!("{index:03} {wide}");
        assert!(transitions::post_message(&mut conn, "t1", "worker-1", &body).is_ok());
    }
    let resp = read_thread(temp.path(), ("swarm-ios", "t1"), 3);
    let bytes = DaemonMessage::Response(resp.clone()).encode().unwrap();
    assert!(bytes.len() <= MAX_PLAINTEXT, "{} bytes", bytes.len());
    let thread = resp.swarm_thread.unwrap();
    assert!(!thread.messages.is_empty() && thread.messages.len() < MAX_MESSAGES);
    let last = format!("{:03}", MAX_MESSAGES - 1);
    assert!(
        thread
            .messages
            .last()
            .is_some_and(|m| m.body.starts_with(&last))
    );
}
