//! Push kinds, threads, badge, collapse ids and swarm pushes.
use super::*;
use terminator_core::remote_relay::Scope;
use terminator_core::swarm::{BoardConfig, DEFAULT_LEASE_SECS, EscalateInput, db, events};
use terminator_relay_proto::control::PushRequest;
use terminator_relay_proto::push::{PushAlert, kind};

pub(super) fn open_push(
    f: &Fixture,
    relay: &FakeRelay,
    key: &LocalSigner,
    pushed: &PushRequest,
) -> PushAlert {
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    let stored = relock(&f.shared.remote_relay.store)
        .find(&device)
        .unwrap()
        .clone();
    let push_key = keys::unb64_array::<32>(&stored.push_key).unwrap();
    let target = PushTarget {
        key: &push_key,
        room_id: relay.room(),
        device_id: &device,
    };
    let (_, alert) = push::open(target, &pushed.payload).unwrap();
    let thread = alert.thread.as_deref().expect("every push has a thread");
    assert_eq!(
        pushed.collapse.as_deref(),
        Some(push::collapse_id(&push_key, thread).unwrap().as_str()),
        "collapse id is the keyed hash of the thread"
    );
    assert!(
        !pushed
            .collapse
            .as_deref()
            .unwrap_or_default()
            .contains(thread)
    );
    alert
}

fn terminal_ctx<'a>(f: &'a Fixture, host: &'a SharedHost, offset_ms: u64) -> Ctx<'a> {
    Ctx {
        terminal: true,
        ..ctx(f, host, offset_ms)
    }
}

fn board(root: &std::path::Path) -> std::path::PathBuf {
    let cfg = BoardConfig {
        id: "b1".into(),
        name: "Ship it".into(),
        goal: "Goal".into(),
        project_id: "p1".into(),
        project_path: root.to_path_buf(),
        lead_command: None,
        worker_command: "claude".into(),
        reviewer_command: None,
        max_workers: 2,
        lease_secs: DEFAULT_LEASE_SECS,
        auto_worktree: false,
        lead_session: None,
        created_at: terminator_core::now(),
        ended: false,
    };
    db::create_board(root, &cfg).unwrap()
}

fn escalate(dir: &std::path::Path, key: &str, question: &str) {
    let mut conn = db::open_db(dir).unwrap();
    terminator_core::swarm::transitions::escalate_decision(
        &mut conn,
        &EscalateInput {
            key,
            actor: "lead",
            question,
            recommendation: None,
        },
    )
    .unwrap();
}

#[test]
fn notice_push_carries_kind_thread_badge_and_a_collapse_id() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &ctx(&f, &host, 0)), token);
    let first = relock(&f.shared.state).notifications[0].clone();
    relock(&f.shared.state).notifications.push(Notification {
        id: "n2".into(),
        created: 2,
        ..first
    });
    let tick = ctx(&f, &host, 10_000);
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    let pushed = relay.pushes.last().expect("notice push").clone();
    let alert = open_push(&f, &relay, &key, &pushed);
    assert_eq!(alert.notice.as_deref(), Some("n2"));
    assert_eq!(alert.kind.as_deref(), Some(kind::NEEDS_YOU));
    assert_eq!(alert.badge, Some(2), "without sessions, each notice counts");
    // Terminal access is off: no session id leaves the daemon.
    assert_eq!(alert.session, None);
    assert!(alert.thread.unwrap().starts_with("agent:"));
    assert_eq!((alert.board, alert.task, alert.body), (None, None, None));
}

#[test]
fn the_badge_counts_each_waiting_session_once_like_needs_you() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &ctx(&f, &host, 0)), token);
    {
        let mut state = relock(&f.shared.state);
        state.settings.remote_relay.terminal = true;
        let first = state.notifications[0].clone();
        // Two terminals with the same name are two rows.
        let second = Session {
            id: "s2".into(),
            ..state.sessions[0].clone()
        };
        state.sessions.push(second);
        // n1 and the permission prompt share a session. The snoozed notice
        // of s2 still counts, like in the app; dismissed, resolved and
        // finished ones do not.
        let waiting = AgentState::WaitingInput;
        for (id, session, notice_state, snoozed, dismissed, resolved) in [
            ("n2", "s1", AgentState::WaitingPermission, 0, false, false),
            ("n3", "s2", waiting, u64::MAX, false, false),
            ("n4", "s2", AgentState::Completed, 0, false, false),
            ("n5", "s2", waiting, 0, true, false),
            ("n6", "s2", waiting, 0, false, true),
        ] {
            state.notifications.push(Notification {
                id: id.into(),
                session_id: session.into(),
                state: notice_state,
                snoozed_until: snoozed,
                dismissed,
                resolved,
                ..first.clone()
            });
        }
    }
    let tick = terminal_ctx(&f, &host, 10_000);
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    let pushed = relay.pushes.last().expect("notice push").clone();
    let alert = open_push(&f, &relay, &key, &pushed);
    assert_eq!(alert.badge, Some(2), "s1 and s2");
}

#[test]
fn swarm_pushes_merge_per_board_never_repeat_and_summarize_the_end() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &ctx(&f, &host, 0)), token);
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    relock(&f.shared.remote_relay.store)
        .set_scope(&device, Scope::View)
        .unwrap();
    let data = f.shared.paths.data.clone();
    let dir = board(&data);
    let runner = events::hold_runner(&dir).unwrap();
    escalate(&dir, "old", "Already waiting before the first scan?");

    let mut at = 1_000;
    let mut step = |engine: &mut Engine, relay: &mut FakeRelay| {
        at += 11_000;
        let tick = terminal_ctx(&f, &host, at);
        engine.tick(&tick);
        relay.pump(engine, &tick);
        relay.pushes.len()
    };
    let before = step(&mut engine, &mut relay);
    assert_eq!(before, relay.pushes.len());
    // The first scan only records what is there.
    assert_eq!(step(&mut engine, &mut relay), before);

    escalate(&dir, "deploy", "Deploy today?");
    let after = step(&mut engine, &mut relay);
    assert_eq!(after, before + 1, "one push for one new decision");
    let alert = open_push(&f, &relay, &key, &relay.pushes[after - 1].clone());
    assert_eq!(alert.kind.as_deref(), Some(kind::WORKER_BLOCKED));
    assert_eq!(alert.title, "Swarm · Ship it");
    assert_eq!(
        alert.body, None,
        "the question needs the notice-text opt-in"
    );
    assert_eq!(
        (alert.board.as_deref(), alert.task.as_deref()),
        (Some("b1"), Some("deploy"))
    );
    assert_eq!(alert.thread.as_deref(), Some("board:b1/task:deploy"));
    assert_eq!(alert.notice, None);
    assert_eq!(
        step(&mut engine, &mut relay),
        after,
        "no repeat on later scans"
    );

    escalate(&dir, "a", "A?");
    escalate(&dir, "b", "B?");
    escalate(&dir, "c", "C?");
    let burst = step(&mut engine, &mut relay);
    assert_eq!(burst, after + 1, "a board-wide burst is one push");
    let alert = open_push(&f, &relay, &key, &relay.pushes[burst - 1].clone());
    assert_eq!(alert.title, "Swarm · Ship it · 3 tasks need you");
    assert_eq!(
        (alert.task, alert.thread.as_deref()),
        (None, Some("board:b1"))
    );

    // A restarted engine reads what was pushed and repeats nothing.
    let mut engine = Engine::new(Arc::clone(&identity));
    relay.daemon_connects();
    relay.pump(&mut engine, &ctx(&f, &host, 0));
    assert_eq!(step(&mut engine, &mut relay), burst);

    drop(runner);
    db::set_ended(&db::open_db(&dir).unwrap(), true).unwrap();
    let ended = step(&mut engine, &mut relay);
    assert_eq!(ended, burst + 1, "one summary when the board ends");
    let alert = open_push(&f, &relay, &key, &relay.pushes[ended - 1].clone());
    assert_eq!(alert.kind.as_deref(), Some(kind::SWARM_FINISHED));
    assert_eq!(alert.title, "Swarm · Ship it · 0 of 5 done");
    assert_eq!(step(&mut engine, &mut relay), ended);
}

#[test]
fn swarm_pushes_need_terminal_access_and_view_scope() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &ctx(&f, &host, 0)), token);
    let dir = board(&f.shared.paths.data);
    let _runner = events::hold_runner(&dir).unwrap();
    let mut at = 1_000;
    let mut tick = |engine: &mut Engine, relay: &mut FakeRelay, terminal: bool| {
        at += 11_000;
        let c = Ctx {
            terminal,
            ..ctx(&f, &host, at)
        };
        engine.tick(&c);
        relay.pump(engine, &c);
        relay.pushes.len()
    };
    let base = tick(&mut engine, &mut relay, true);
    escalate(&dir, "q1", "Q1?");
    // Notices scope (the default) gets no swarm push.
    assert_eq!(tick(&mut engine, &mut relay, true), base);
    escalate(&dir, "q2", "Q2?");
    // Terminal access off: no scan at all.
    assert_eq!(tick(&mut engine, &mut relay, false), base);
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    relock(&f.shared.remote_relay.store)
        .set_scope(&device, Scope::View)
        .unwrap();
    // Back on with View scope: only the decision not seen before pushes.
    assert_eq!(tick(&mut engine, &mut relay, true), base + 1);
}

/// A paired phone with an APNs token and View scope, and a running board.
fn swarm_rig() -> (Fixture, SharedHost, Engine, FakeRelay, LocalSigner) {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &ctx(&f, &host, 0)), token);
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    relock(&f.shared.remote_relay.store)
        .set_scope(&device, Scope::View)
        .unwrap();
    (f, host, engine, relay, key)
}

#[test]
fn an_unsent_swarm_push_survives_a_disconnect_and_a_restart() {
    let (f, host, mut engine, mut relay, key) = swarm_rig();
    let dir = board(&f.shared.paths.data);
    let _runner = events::hold_runner(&dir).unwrap();
    let mut at = 1_000;
    let mut step = |engine: &mut Engine, relay: &mut FakeRelay| {
        at += 11_000;
        let tick = terminal_ctx(&f, &host, at);
        engine.tick(&tick);
        relay.pump(engine, &tick);
        relay.pushes.len()
    };
    let base = step(&mut engine, &mut relay);

    // Queued but not sent when the socket closes: sent after reconnecting.
    escalate(&dir, "deploy", "Deploy today?");
    engine.exhaust_control_budget_for_test();
    assert_eq!(step(&mut engine, &mut relay), base);
    engine.disconnected(&f.shared.remote_relay, &f.shared);
    relay.daemon_connects();
    relay.pump(&mut engine, &ctx(&f, &host, 0));
    engine.release_control_budget_for_test();
    let sent = step(&mut engine, &mut relay);
    assert_eq!(sent, base + 1);
    let alert = open_push(&f, &relay, &key, &relay.pushes[sent - 1].clone());
    assert_eq!(alert.task.as_deref(), Some("deploy"));
    assert_eq!(step(&mut engine, &mut relay), sent, "no repeat");

    // Queued but not sent when the daemon stops: pushed after the restart.
    escalate(&dir, "merge", "Merge?");
    engine.exhaust_control_budget_for_test();
    assert_eq!(step(&mut engine, &mut relay), sent);
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(identity);
    relay.daemon_connects();
    relay.pump(&mut engine, &ctx(&f, &host, 0));
    let again = step(&mut engine, &mut relay);
    assert_eq!(again, sent + 1);
    let alert = open_push(&f, &relay, &key, &relay.pushes[again - 1].clone());
    assert_eq!(alert.task.as_deref(), Some("merge"));
    assert_eq!(step(&mut engine, &mut relay), again);
}

#[test]
fn a_long_swarm_question_is_cleaned_capped_or_left_out_never_dropped() {
    let (f, host, mut engine, mut relay, key) = swarm_rig();
    let dir = board(&f.shared.paths.data);
    let _runner = events::hold_runner(&dir).unwrap();
    let mut at = 1_000;
    let mut step = |engine: &mut Engine, relay: &mut FakeRelay| {
        at += 11_000;
        let tick = Ctx {
            include_text: true,
            ..terminal_ctx(&f, &host, at)
        };
        engine.tick(&tick);
        relay.pump(engine, &tick);
        relay.pushes.len()
    };
    let base = step(&mut engine, &mut relay);
    escalate(
        &dir,
        "wide",
        &format!("Ship\u{202E}\n{}", "é".repeat(3_000)),
    );
    let sent = step(&mut engine, &mut relay);
    assert_eq!(sent, base + 1);
    let alert = open_push(&f, &relay, &key, &relay.pushes[sent - 1].clone());
    let body = alert.body.expect("the cleaned question fits");
    assert!(body.starts_with("Ship é"));
    assert!(body.len() <= 1024);

    // Escaped quotes and a long task key outgrow the payload: the push
    // goes without its body.
    let long_key = "q".repeat(64);
    escalate(&dir, &long_key, &"\"".repeat(3_000));
    let bare = step(&mut engine, &mut relay);
    assert_eq!(bare, sent + 1);
    let alert = open_push(&f, &relay, &key, &relay.pushes[bare - 1].clone());
    assert_eq!(alert.task.as_deref(), Some(long_key.as_str()));
    assert_eq!(alert.body, None);
}
