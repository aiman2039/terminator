//! Unit tests for Swarm GUI decisions, inspector dispatch, formatting, and
//! multi-action queue + draft restore.
use super::*;
use std::sync::mpsc::channel;
use terminator_core::swarm::{CHANNEL_DECISIONS, CHANNEL_WORK, Task, TaskState};

fn sample_task(key: &str, channel: &str, state: TaskState, brief: &str) -> Task {
    Task {
        key: key.to_owned(),
        channel: channel.to_owned(),
        role: "worker".to_owned(),
        brief: brief.to_owned(),
        state,
        labels: BTreeMap::new(),
        needs: Vec::new(),
        claimed_by: None,
        lease_until: None,
        block_kind: None,
        block_reason: None,
        result_note: None,
        worktree_name: None,
        worktree_path: None,
        session_id: None,
        created_by: "lead".to_owned(),
        created_at: 0,
        updated_at: 0,
        attempts: 0,
    }
}

#[test]
fn decision_hints_parse_options_and_recommendation() {
    let task = sample_task(
        "dec-1",
        CHANNEL_DECISIONS,
        TaskState::Blocked,
        "Which storage engine?\nOptions: SQLite | Postgres | DuckDB\n\nRecommendation: SQLite",
    );
    let hints = decisions::decision_hints(&task);
    assert_eq!(hints.recommendation.as_deref(), Some("SQLite"));
    assert_eq!(hints.options, vec!["SQLite", "Postgres", "DuckDB"]);
    assert!(decisions::option_is_recommended(
        "sqlite",
        hints.recommendation.as_deref()
    ));
    assert!(!decisions::option_is_recommended(
        "Postgres",
        hints.recommendation.as_deref()
    ));
}

#[test]
fn decision_hints_fall_back_from_block_reason_to_brief() {
    let mut task = sample_task(
        "work-1",
        CHANNEL_WORK,
        TaskState::Blocked,
        "Implement rate limiter",
    );
    task.block_reason =
        Some("Pick default limit. Options: 100 rpm | 500 rpm. Recommended: 100 rpm".to_owned());
    let hints = decisions::decision_hints(&task);
    assert_eq!(hints.recommendation.as_deref(), Some("100 rpm"));
    assert_eq!(hints.options, vec!["100 rpm", "500 rpm"]);
}

#[test]
fn inspector_dispatches_decide_for_blocked_decisions_and_unblock_for_work() {
    let dir = PathBuf::from("/tmp/board");
    let decision = sample_task("dec-2", CHANNEL_DECISIONS, TaskState::Blocked, "Ship now?");
    assert_eq!(
        inspector::unblock_action(dir.clone(), &decision),
        SwarmAct::Decide(dir.clone(), "dec-2".to_owned(), DecideSource::Inspector)
    );
    assert_eq!(
        inspector::unblock_button_label(&decision, false),
        "Approve & Resolve"
    );

    let work = sample_task("task-2", CHANNEL_WORK, TaskState::Blocked, "Fix bug");
    assert_eq!(
        inspector::unblock_action(dir.clone(), &work),
        SwarmAct::UnblockTask(dir, "task-2".to_owned())
    );
    assert_eq!(
        inspector::unblock_button_label(&work, false),
        "Answer & Unblock"
    );
    assert_eq!(
        inspector::unblock_button_label(&work, true),
        "Run on this computer"
    );
}

#[test]
fn human_readable_lease_and_message_age_formatting() {
    assert_eq!(columns::format_lease_remaining(100, 100), "expired");
    assert_eq!(columns::format_lease_remaining(90, 100), "expired");
    assert_eq!(columns::format_lease_remaining(145, 100), "<1m left");
    assert_eq!(columns::format_lease_remaining(340, 100), "4m left");
    assert_eq!(columns::format_lease_remaining(7300, 100), "2h left");

    assert_eq!(inspector::format_message_age(90, 100), "10s ago");
    assert_eq!(inspector::format_message_age(100, 400), "5m ago");
    assert_eq!(inspector::format_message_age(100, 7300), "2h ago");
}

#[test]
fn swarm_state_queues_multiple_actions_and_drains_without_dropping() {
    let mut state = SwarmState::default();
    let (tx1, rx1) = channel();
    let (tx2, rx2) = channel();
    state.push_action(rx1);
    state.push_action(rx2);
    assert!(state.has_pending_actions());

    tx1.send(ActionResult {
        outcome: Ok(Some("Worker limit set to 4.".to_owned())),
        restore: None,
    })
    .unwrap();
    let first = state.poll_actions();
    assert!(first.succeeded);
    assert_eq!(first.infos, vec!["Worker limit set to 4."]);
    assert_eq!(first.errors.len(), 0);
    // Second in-flight action must still be tracked.
    assert!(state.has_pending_actions());

    tx2.send(ActionResult {
        outcome: Ok(Some("Worker limit set to 5.".to_owned())),
        restore: None,
    })
    .unwrap();
    let second = state.poll_actions();
    assert!(second.succeeded);
    assert_eq!(second.infos, vec!["Worker limit set to 5."]);
    assert!(!state.has_pending_actions());
}

#[test]
fn swarm_state_restores_drafts_on_failed_write_without_clobbering_new_input() {
    let mut state = SwarmState::default();
    let (tx_reply, rx_reply) = channel();
    let (tx_dec, rx_dec) = channel();
    let (tx_task, rx_task) = channel();
    state.push_action(rx_reply);
    state.push_action(rx_dec);
    state.push_action(rx_task);

    // User already typed a new reply for task-2, so restore must not clobber it.
    state
        .reply_drafts
        .insert("task-2".to_owned(), "newer draft".to_owned());
    let (tx_keep, rx_keep) = channel();
    state.push_action(rx_keep);

    tx_reply
        .send(ActionResult {
            outcome: Err("db locked".to_owned()),
            restore: Some(DraftRestore::Reply {
                key: "task-1".to_owned(),
                text: "keep this reply".to_owned(),
            }),
        })
        .unwrap();
    tx_dec
        .send(ActionResult {
            outcome: Err("db locked".to_owned()),
            restore: Some(DraftRestore::Decision {
                key: "dec-1".to_owned(),
                text: "SQLite".to_owned(),
            }),
        })
        .unwrap();
    tx_task
        .send(ActionResult {
            outcome: Err("duplicate key".to_owned()),
            restore: Some(DraftRestore::QuickTask(QuickTaskDraft {
                open: true,
                key: "api".to_owned(),
                role: "worker".to_owned(),
                brief: "Build API".to_owned(),
                needs: "db".to_owned(),
            })),
        })
        .unwrap();
    tx_keep
        .send(ActionResult {
            outcome: Err("db locked".to_owned()),
            restore: Some(DraftRestore::Reply {
                key: "task-2".to_owned(),
                text: "older draft".to_owned(),
            }),
        })
        .unwrap();

    let poll = state.poll_actions();
    assert!(!poll.succeeded);
    assert_eq!(poll.errors.len(), 4);
    assert_eq!(
        state.reply_drafts.get("task-1").map(String::as_str),
        Some("keep this reply")
    );
    assert_eq!(
        state.reply_drafts.get("task-2").map(String::as_str),
        Some("newer draft")
    );
    assert_eq!(
        state.decision_drafts.get("dec-1").map(String::as_str),
        Some("SQLite")
    );
    assert!(state.quick_task.open);
    assert_eq!(state.quick_task.key, "api");
    assert_eq!(state.quick_task.brief, "Build API");
}
