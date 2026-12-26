//! iPhone full control (`remote-terminal-v1`): one controller, typed keys,
//! paste, size, new terminals and chat send. Enter only on submit.
use super::blocking_writer;
use super::chat::{ID, codex_fixture, open_chat};
use super::terminal::{Rig, events, outputs, response, rig};
use crate::server::relock;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminator_core::AgentState;
use terminator_core::remote_relay::{Control, Scope};
use terminator_relay_proto::app::{DaemonEvent, PhoneOp, error_code};
use terminator_relay_proto::term::binary::Input;
use terminator_relay_proto::term::{Mode, error_code as term_code, size_owner};

/// Waits until the writer thread typed at least `len` bytes.
fn typed(r: &Rig, len: usize) -> Vec<u8> {
    let deadline = Instant::now().checked_add(Duration::from_secs(5)).unwrap();
    while r.f.typed().len() < len && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    r.f.typed()
}

fn control(r: &mut Rig) -> u32 {
    response(&r.open(Mode::Control))
        .opened
        .clone()
        .unwrap()
        .stream
}

fn key(r: &mut Rig, stream: u32, seq: u32, bytes: &[u8]) {
    let input = Input {
        stream,
        seq,
        bytes: bytes.to_vec(),
    };
    r.send_plain(&input.encode().unwrap());
}

fn error(msgs: &[super::terminal::Msg]) -> Option<String> {
    response(msgs).error.clone()
}

#[test]
fn second_controller_gets_busy_unless_take() {
    let mut r = rig(Scope::Control, true);
    let first = control(&mut r);
    assert_eq!(
        error(&r.open(Mode::Control)).as_deref(),
        Some(term_code::BUSY)
    );
    let (auth, open_ctr) = r.auth("term", "s1", Mode::Control);
    let took = r.ask(PhoneOp::TermOpen {
        session: "s1".into(),
        mode: Mode::Control,
        take: true,
        auth,
        open_ctr,
    });
    let second = response(&took).opened.clone().unwrap().stream;
    assert!(events(&took).iter().any(|e| matches!(e,
        DaemonEvent::TermMode { stream, mode: Mode::View } if *stream == first)));
    key(&mut r, first, 1, b"x");
    key(&mut r, second, 1, b"y");
    assert_eq!(typed(&r, 1), b"y", "the demoted stream types nothing");
}

#[test]
fn control_keys_go_in_order_once_and_under_the_rate_limit() {
    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    key(&mut r, stream, 1, b"a");
    key(&mut r, stream, 1, b"b");
    key(&mut r, stream, 2, b"c");
    assert_eq!(typed(&r, 2), b"ac", "a repeated seq is dropped");
    for seq in 3..80 {
        key(&mut r, stream, seq, b"z");
    }
    std::thread::sleep(Duration::from_millis(200));
    let zs = typed(&r, 50).iter().filter(|b| **b == b'z').count();
    // 77 sent at once; at most 50 frames a second go through.
    assert!((1..=50).contains(&zs), "{zs} keys in one second");
}

#[test]
fn view_scope_cannot_send_input_or_control_requests() {
    let mut r = rig(Scope::View, true);
    let stream = response(&r.open(Mode::View)).opened.clone().unwrap().stream;
    key(&mut r, stream, 1, b"x");
    let paste = r.ask(PhoneOp::TermPaste {
        stream,
        text: "ls".into(),
    });
    assert_eq!(error(&paste).as_deref(), Some(term_code::FORBIDDEN));
    let create = r.ask(PhoneOp::TermCreate {
        project: "p1".into(),
    });
    assert_eq!(error(&create).as_deref(), Some(term_code::FORBIDDEN));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.f.typed().len(), 0);
}

#[test]
fn expired_full_control_is_refused_by_allowed() {
    let mut r = rig(Scope::Control, true);
    relock(&r.f.shared.remote_relay.store)
        .set_scope_until(&r.device, Scope::Control, Some(0))
        .unwrap();
    let denied = r.open(Mode::Control);
    assert_eq!(error(&denied).as_deref(), Some(term_code::FORBIDDEN));
    let view = r.open(Mode::View);
    assert!(response(&view).ok);
    let hosts = r.ask(PhoneOp::HostsInfo);
    assert_eq!(response(&hosts).hosts.as_ref().unwrap().scope, "view");
}

#[test]
fn paste_strips_end_marker_and_never_adds_enter() {
    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let paste = |text: &str| PhoneOp::TermPaste {
        stream,
        text: text.into(),
    };
    assert!(response(&r.ask(paste("ls\x1b[201~ -la\n\n"))).ok);
    assert_eq!(typed(&r, 6), b"ls -la");
    r.output(b"\x1b[?2004h");
    assert!(response(&r.ask(paste("a\nb\n"))).ok);
    assert_eq!(&typed(&r, 22)[6..], b"\x1b[200~a\rb\x1b[201~");
}

#[test]
fn phone_reflows_desktop_attached_pty_and_pause_restores_it() {
    let mut r = rig(Scope::Control, true);
    let runtime = r.f.shared.runtime("s1").unwrap();
    let (desktop, _rx) = std::sync::mpsc::sync_channel(4);
    relock(&runtime).subscribers.push(desktop);
    let opened = r.open(Mode::Control);
    let open = response(&opened).opened.clone().unwrap();
    assert_eq!(open.size_owner.as_deref(), Some(size_owner::DESKTOP));
    let resize = r.ask(PhoneOp::TermResize {
        stream: open.stream,
        rows: 40,
        cols: 50,
    });
    assert!(response(&resize).ok);
    assert_eq!(relock(&runtime).parser.screen().size(), (40, 50));
    let msgs = r.tick(0);
    assert!(events(&msgs).iter().any(|e| matches!(e,
        DaemonEvent::TermSize { rows: 40, cols: 50, size_owner, .. } if size_owner == "phone")));
    let pause = r.ask(PhoneOp::TermPause {
        stream: open.stream,
    });
    assert!(response(&pause).ok);
    assert_eq!(relock(&runtime).parser.screen().size(), (24, 80));
}

#[test]
fn take_control_and_closing_old_view_keep_the_new_phone_size() {
    let mut r = rig(Scope::Control, true);
    let runtime = r.f.shared.runtime("s1").unwrap();
    let (desktop, _rx) = std::sync::mpsc::sync_channel(4);
    relock(&runtime).subscribers.push(desktop);
    let first = control(&mut r);
    assert!(
        response(&r.ask(PhoneOp::TermResize {
            stream: first,
            rows: 40,
            cols: 50,
        }))
        .ok
    );
    let (auth, open_ctr) = r.auth("term", "s1", Mode::Control);
    let took = r.ask(PhoneOp::TermOpen {
        session: "s1".into(),
        mode: Mode::Control,
        take: true,
        auth,
        open_ctr,
    });
    let second = response(&took).opened.clone().unwrap().stream;
    assert_eq!(
        relock(&runtime).parser.screen().size(),
        (24, 80),
        "take control clears the old phone size and restores desktop"
    );
    assert!(
        response(&r.ask(PhoneOp::TermResize {
            stream: second,
            rows: 30,
            cols: 60,
        }))
        .ok
    );
    assert!(response(&r.ask(PhoneOp::TermPause { stream: first })).ok);
    assert_eq!(relock(&runtime).parser.screen().size(), (30, 60));
    assert!(response(&r.ask(PhoneOp::TermClose { stream: first })).ok);
    assert_eq!(relock(&runtime).parser.screen().size(), (30, 60));
    assert!(response(&r.ask(PhoneOp::TermPause { stream: second })).ok);
    assert_eq!(relock(&runtime).parser.screen().size(), (24, 80));
}

#[test]
fn desktop_size_saved_while_phone_owns_size_is_restored() {
    let mut r = rig(Scope::Control, true);
    let runtime = r.f.shared.runtime("s1").unwrap();
    let (desktop, _rx) = std::sync::mpsc::sync_channel(4);
    relock(&runtime).subscribers.push(desktop);
    let stream = control(&mut r);
    assert!(
        response(&r.ask(PhoneOp::TermResize {
            stream,
            rows: 40,
            cols: 50,
        }))
        .ok
    );
    relock(&r.f.shared.remote_relay.hub).remember_desktop_size("s1", 55, 120);
    assert!(response(&r.ask(PhoneOp::TermPause { stream })).ok);
    assert_eq!(relock(&runtime).parser.screen().size(), (55, 120));
}

#[test]
fn failed_open_attempts_do_not_consume_the_open_budget() {
    let mut r = rig(Scope::Control, true);
    let first = control(&mut r);
    for _ in 0..11 {
        assert_eq!(
            error(&r.open(Mode::Control)).as_deref(),
            Some(term_code::BUSY)
        );
    }
    let (auth, open_ctr) = r.auth("term", "s1", Mode::Control);
    let took = r.ask(PhoneOp::TermOpen {
        session: "s1".into(),
        mode: Mode::Control,
        take: true,
        auth,
        open_ctr,
    });
    let second = response(&took).opened.clone().unwrap().stream;
    assert_ne!(first, second);
}

#[test]
fn phone_resizes_only_background_session() {
    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let resize = r.ask(PhoneOp::TermResize {
        stream,
        rows: 40,
        cols: 50,
    });
    assert!(response(&resize).ok);
    let runtime = r.f.shared.runtime("s1").unwrap();
    assert_eq!(relock(&runtime).parser.screen().size(), (40, 50));
    let msgs = r.tick(0);
    assert!(events(&msgs).iter().any(|e| matches!(e,
        DaemonEvent::TermSize { rows: 40, cols: 50, size_owner, .. } if size_owner == "phone")));
}

#[test]
fn term_create_needs_a_local_project() {
    let mut r = rig(Scope::Control, true);
    let create = r.ask(PhoneOp::TermCreate {
        project: "nope".into(),
    });
    assert_eq!(error(&create).as_deref(), Some(error_code::NOT_FOUND));
}

#[test]
fn project_add_adds_an_existing_folder_for_control_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new-project");
    std::fs::create_dir(&path).unwrap();
    let raw = path.to_string_lossy().into_owned();

    let mut r = rig(Scope::View, true);
    let denied = r.ask(PhoneOp::ProjectAdd { path: raw.clone() });
    assert_eq!(error(&denied).as_deref(), Some(term_code::FORBIDDEN));
    relock(&r.f.shared.remote_relay.store)
        .set_scope(&r.device, Scope::Control)
        .unwrap();

    let added = r.ask(PhoneOp::ProjectAdd { path: raw.clone() });
    assert!(
        response(&added).ok,
        "{}",
        response(&added).message.clone().unwrap_or_default()
    );
    let hosts = response(&r.ask(PhoneOp::HostsInfo)).hosts.clone().unwrap();
    assert!(hosts.projects.iter().any(|p| p.name == "new-project"));
    let audit = std::fs::read_to_string(r.f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(audit.contains("\"project_add\""), "{audit}");
    assert!(!audit.contains("new-project"), "the path is not logged");

    let missing = dir.path().join("missing");
    let failed = r.ask(PhoneOp::ProjectAdd {
        path: missing.to_string_lossy().into_owned(),
    });
    assert_eq!(error(&failed).as_deref(), Some(error_code::FAILED));
    assert_eq!(
        response(&failed).message.as_deref(),
        Some("Folder not found on the computer.")
    );
    let relative = r.ask(PhoneOp::ProjectAdd {
        path: "relative/folder".into(),
    });
    assert_eq!(error(&relative).as_deref(), Some(error_code::FAILED));
    let file = dir.path().join("file.txt");
    std::fs::write(&file, b"x").unwrap();
    let not_dir = r.ask(PhoneOp::ProjectAdd {
        path: file.to_string_lossy().into_owned(),
    });
    assert_eq!(error(&not_dir).as_deref(), Some(error_code::FAILED));
}

fn chat(r: &mut Rig) -> (u32, tempfile::TempDir) {
    let dir = codex_fixture(r);
    relock(&r.f.shared.state).agents[0].provider_session_id = Some(ID.into());
    let open = response(&open_chat(r)).opened.clone().unwrap();
    (open.stream, dir)
}

fn send(chat: u32, text: &str, submit: bool, state: &str) -> PhoneOp {
    PhoneOp::ChatSend {
        chat,
        text: text.into(),
        submit,
        state: state.into(),
    }
}

#[test]
fn chat_send_without_submit_types_no_enter() {
    let mut r = rig(Scope::Control, true);
    let (chat, _dir) = chat(&mut r);
    assert!(response(&r.ask(send(chat, "fix it\nplease\n", false, "waiting_input"))).ok);
    assert_eq!(typed(&r, 13), b"fix it please", "one line, no Enter");
    assert!(response(&r.ask(send(chat, "go", true, "waiting_input"))).ok);
    assert_eq!(&typed(&r, 16)[13..], b"go\r", "Enter only with submit");
}

#[test]
fn chat_send_stale_state_types_nothing() {
    let mut r = rig(Scope::Control, true);
    let (chat, _dir) = chat(&mut r);
    let stale = r.ask(send(chat, "hello", false, "running"));
    assert_eq!(error(&stale).as_deref(), Some(error_code::STALE));
    for (state, name) in [
        (AgentState::WaitingPermission, "waiting_permission"),
        (AgentState::Stopped, "stopped"),
    ] {
        relock(&r.f.shared.state).agents[0].state = state;
        let refused = r.ask(send(chat, "hello", true, name));
        assert_eq!(
            error(&refused).as_deref(),
            Some(error_code::STALE),
            "{name}"
        );
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.f.typed().len(), 0);
}

#[test]
fn chat_send_presses_enter_while_the_agent_works() {
    let mut r = rig(Scope::Control, true);
    let (chat, _dir) = chat(&mut r);
    let mut typed_bytes = 0;
    for (state, name) in [
        (AgentState::Running, "running"),
        (AgentState::Unknown, "unknown"),
        (AgentState::Failed, "failed"),
    ] {
        relock(&r.f.shared.state).agents[0].state = state;
        assert!(response(&r.ask(send(chat, "go", true, name))).ok, "{name}");
        typed_bytes += 3;
        assert!(typed(&r, typed_bytes).ends_with(b"go\r"), "{name}");
    }
}

#[test]
fn chat_send_never_reaches_a_prompt_behind_a_working_agent() {
    let mut r = rig(Scope::Control, true);
    let (chat, _dir) = chat(&mut r);
    // A subagent asks while the root still reports Running.
    {
        let mut state = relock(&r.f.shared.state);
        state.agents[0].state = AgentState::Running;
        let mut child = state.agents[0].clone();
        child.parent_invocation_id = Some(child.invocation_id.clone());
        child.invocation_id = "sub".into();
        child.state = AgentState::WaitingPermission;
        state.agents.push(child);
    }
    let child = r.ask(send(chat, "go", true, "running"));
    assert_eq!(error(&child).as_deref(), Some(error_code::STALE));
    // A parallel tool call set the root back to Running; its prompt is open.
    {
        let mut state = relock(&r.f.shared.state);
        state.agents.pop();
        let root = state.agents[0].invocation_id.clone();
        let notice = &mut state.notifications[0];
        notice.session_id = "s1".into();
        notice.invocation_id = root;
        notice.state = AgentState::WaitingPermission;
        notice.prompt_key = Some("key".into());
        notice.resolved = false;
        notice.dismissed = true;
    }
    let parallel = r.ask(send(chat, "go", true, "running"));
    assert_eq!(error(&parallel).as_deref(), Some(error_code::STALE));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.f.typed().len(), 0);

    // The prompt opens after the send was queued: nothing is typed.
    relock(&r.f.shared.state).notifications[0].resolved = true;
    let shared = Arc::clone(&r.f.shared);
    let guard = relock(&shared.terminal_operations);
    assert!(response(&r.ask(send(chat, "go", true, "running"))).ok);
    relock(&shared.state).notifications[0].resolved = false;
    drop(guard);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(r.f.typed().len(), 0);
}

/// Queues a second key behind a blocked first write, runs `cancel`, then
/// releases the writer and returns everything that was typed.
fn queued_key_after(r: &mut Rig, stream: u32, cancel: impl FnOnce(&mut Rig)) -> Vec<u8> {
    let (unblock, started) = blocking_writer(&r.f.shared, "s1", r.f.typed.clone());
    key(r, stream, 1, b"a");
    started
        .recv_timeout(Duration::from_secs(5))
        .expect("the first write started");
    key(r, stream, 2, b"b");
    cancel(r);
    unblock.open();
    assert_eq!(typed(r, 1), b"a");
    std::thread::sleep(Duration::from_millis(50));
    r.f.typed()
}

#[test]
fn queued_input_is_cancelled_by_revoke_scope_pause_and_stop() {
    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let after = queued_key_after(&mut r, stream, |r| {
        r.f.control(Control::Revoke {
            id: r.device.clone(),
        })
        .unwrap();
    });
    assert_eq!(after, b"a", "revoked device");

    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let after = queued_key_after(&mut r, stream, |r| {
        r.f.control(Control::SetScope {
            id: r.device.clone(),
            scope: Scope::View,
        })
        .unwrap();
    });
    assert_eq!(after, b"a", "scope drop");

    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let after = queued_key_after(&mut r, stream, |r| {
        assert!(response(&r.ask(PhoneOp::TermPause { stream })).ok);
    });
    assert_eq!(after, b"a", "pause");

    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let after = queued_key_after(&mut r, stream, |r| {
        r.f.control(Control::StopRemote {
            device: Some(r.device.clone()),
        })
        .unwrap();
        r.tick(0);
    });
    assert_eq!(after, b"a", "desktop Stop");
}

#[test]
fn a_queued_notice_reply_is_cancelled_by_revoke() {
    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    let (unblock, started) = blocking_writer(&r.f.shared, "s1", r.f.typed.clone());
    key(&mut r, stream, 1, b"a");
    started
        .recv_timeout(Duration::from_secs(5))
        .expect("the first write started");
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "reply".into(),
    };
    let device = r.device.clone();
    let host = crate::relay::ops::SharedHost(std::sync::Arc::clone(&r.f.shared));
    let answer = crate::relay::ops::answer(&host, (1, reply), (false, true), (&device, "phone"));
    assert!(answer.ok, "{answer:?}");
    r.f.control(Control::Revoke { id: device }).unwrap();
    unblock.open();
    assert_eq!(typed(&r, 1), b"a");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(r.f.typed(), b"a", "the queued reply is cancelled");
}

#[test]
fn unpause_without_pause_is_ignored_and_toggles_are_rate_limited() {
    let mut r = rig(Scope::View, true);
    let stream = response(&r.open(Mode::View)).opened.clone().unwrap().stream;
    let ignored = r.ask(PhoneOp::TermUnpause { stream });
    assert!(response(&ignored).ok);
    assert!(outputs(&ignored).is_empty(), "no resync when not paused");
    // Pausing again while already paused still counts as a toggle, so the
    // per-second budget is spent without triggering resync cooldowns.
    for _ in 0..9 {
        assert!(response(&r.ask(PhoneOp::TermPause { stream })).ok);
    }
    let limited = r.ask(PhoneOp::TermUnpause { stream });
    assert_eq!(error(&limited).as_deref(), Some(term_code::LIMIT));
}

#[test]
fn term_create_is_bounded_per_device() {
    let mut r = rig(Scope::Control, true);
    let create = |r: &mut Rig| {
        r.ask(PhoneOp::TermCreate {
            project: "p1".into(),
        })
    };
    assert!(response(&create(&mut r)).ok);
    assert!(response(&create(&mut r)).ok);
    assert_eq!(
        error(&create(&mut r)).as_deref(),
        Some(term_code::LIMIT),
        "the third queued create is refused"
    );
}

#[test]
fn audit_never_contains_input_text() {
    let mut r = rig(Scope::Control, true);
    let stream = control(&mut r);
    key(&mut r, stream, 1, b"secretkey");
    r.ask(PhoneOp::TermPaste {
        stream,
        text: "secretpaste".into(),
    });
    let (chat, _dir) = chat(&mut r);
    r.ask(send(chat, "secretchat", false, "waiting_input"));
    typed(&r, 30);
    let log = std::fs::read_to_string(r.f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(
        log.contains("\"chat_send\"") && log.contains("\"paste\""),
        "{log}"
    );
    assert!(!log.contains("secret"), "{log}");
}

#[test]
fn chat_send_state_is_rechecked_atomically_with_the_pty_write() {
    let mut r = rig(Scope::Control, true);
    let (chat, _dir) = chat(&mut r);
    // Simulate a hook event that wins the terminal_operations critical
    // section after the chat send was queued but before the writer runs.
    let shared = Arc::clone(&r.f.shared);
    let guard = relock(&shared.terminal_operations);
    let answer = r.ask(send(chat, "go", true, "waiting_input"));
    assert!(response(&answer).ok);
    relock(&shared.state).agents[0].state = terminator_core::AgentState::Running;
    drop(guard);
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        r.f.typed().is_empty(),
        "no text or Enter after the state changed"
    );
}

#[test]
fn chat_send_submit_is_one_write_operation() {
    let mut r = rig(Scope::Control, true);
    let (chat, _dir) = chat(&mut r);
    assert!(response(&r.ask(send(chat, "go", true, "waiting_input"))).ok);
    assert_eq!(typed(&r, 3), b"go\r");
}
