//! Allow and deny from the iPhone (`permission-reply-v1`): one fixed key,
//! only while the hook-reported prompt is provably the one the phone shows.
// sarah-allow-file(large_file): scenario tests for the permission gate share one fake relay
use super::fake::FakeRelay;
use super::{Fixture, blocking_writer, ctx, fixture, paired_phone, wait_response};
use crate::relay::gate::{Closed, Gate, HookMark, key_for};

struct FailWriter;

impl std::io::Write for FailWriter {
    fn write(&mut self, _bytes: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("full"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
use crate::relay::engine::Engine;
use crate::relay::ops::{self, Host, SharedHost};
use crate::server::relock;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminator_core::remote_relay::{Control, GatewayCall, GatewayOp, GatewayOut, PromptSignal};
use terminator_core::*;
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{DaemonMessage, PermissionAuth, PhoneOp, Response, error_code};
use terminator_relay_proto::control::DeviceEntry;
use terminator_relay_proto::keys;

const ESC: &[u8] = b"\x1b";

pub(super) struct Agent<'a> {
    f: &'a Fixture,
    kind: &'a str,
    next: u64,
}

impl<'a> Agent<'a> {
    pub(super) fn new(f: &'a Fixture, kind: &'a str) -> Self {
        Self { f, kind, next: 0 }
    }

    pub(super) fn event(&mut self, state: AgentState, prompt: Option<PromptSignal>) -> HookEvent {
        self.next = self.next.saturating_add(1);
        HookEvent {
            protocol_version: PROTOCOL_VERSION,
            event_id: format!("{}-{}", self.kind, self.next),
            terminal_session_id: "s1".into(),
            agent_invocation_id: format!("{}:run", self.kind),
            agent_kind: self.kind.into(),
            provider_session_id: Some("p".into()),
            state,
            request_id: None,
            sequence: None,
            summary: "Needs permission".into(),
            details: String::new(),
            resume: None,
            process: None,
            usage: None,
            prompt,
            idle_reminder: false,
            parent_invocation_id: None,
            subagent_name: None,
            subagent_id: None,
            turn_id: None,
            question_resolved: false,
            notification_only: false,
            subagent_start: false,
        }
    }

    fn hook(&mut self, state: AgentState, prompt: Option<PromptSignal>) {
        let event = self.event(state, prompt);
        self.f.shared.handle(Request::Hook(event)).unwrap();
    }

    pub(super) fn ask_permission(&mut self, key: &str) {
        self.hook(AgentState::Running, None); // PreToolUse
        self.hook(AgentState::WaitingPermission, Some(open(key)));
    }
}

fn open(key: &str) -> PromptSignal {
    PromptSignal::Open {
        key: key.into(),
        tool: "Bash".into(),
        summary: "cargo test".into(),
        truncated: Some(false),
        complete: true,
        details: Vec::new(),
    }
}

/// The notice the phone shows with Allow/Deny: `(notice, event_seq)`.
pub(super) fn shown(host: &SharedHost) -> Option<(String, u64)> {
    host.notices(false, false, None)
        .into_iter()
        .find_map(|n| Some((n.id, n.permission?.event_seq)))
}

const H: [u8; 32] = [7; 32];

fn answer(
    f: &Fixture,
    host: &SharedHost,
    allow: bool,
    (notice, event_seq): (String, u64),
) -> Response {
    answer_from_peer(f, host, allow, (notice, event_seq), [0; 16])
}

#[expect(
    clippy::too_many_arguments,
    reason = "fixture helper carries fixture, host, decision, prompt and peer"
)]
pub(super) fn answer_from_peer(
    f: &Fixture,
    host: &SharedHost,
    allow: bool,
    prompt: (String, u64),
    peer: [u8; 16],
) -> Response {
    answer_signed(f, host, allow, prompt, peer, &LocalSigner::generate())
}

#[expect(
    clippy::too_many_arguments,
    reason = "fixture helper carries fixture, host, decision, prompt, peer and signer"
)]
fn answer_signed(
    f: &Fixture,
    host: &SharedHost,
    allow: bool,
    (notice, event_seq): (String, u64),
    peer: [u8; 16],
    signer: &LocalSigner,
) -> Response {
    let device = keys::device_id(&signer.public_key_bytes()).unwrap();
    relock(&f.shared.remote_relay.store)
        .add(
            DeviceEntry::new(&signer.public_key_bytes(), "Test iPhone").unwrap(),
            1,
            &[7; 32],
        )
        .unwrap();
    let room = f.shared.remote_relay.identity().unwrap().room_id.clone();
    let auth = PermissionAuth {
        notice: &notice,
        event_seq,
        allow,
    }
    .sign(signer, &room, &H)
    .unwrap();
    let op = if allow {
        PhoneOp::Allow {
            notice,
            event_seq,
            auth,
            details: String::new(),
        }
    } else {
        PhoneOp::Deny {
            notice,
            event_seq,
            auth,
        }
    };
    let caller = ops::Caller {
        peer,
        device: &device,
        name: "Test iPhone",
        h: &H,
        room: &room,
    };
    ops::answer_from(host, (9, op), (false, false), &caller)
}

fn stale(response: &Response) -> bool {
    response.error.as_deref() == Some(error_code::STALE)
}

fn no_enter(f: &Fixture) {
    let typed = f.typed();
    assert!(
        !typed.contains(&b'\r') && !typed.contains(&b'\n'),
        "{typed:?}"
    );
}

#[test]
fn allow_sends_exactly_one_and_the_notice_is_used_once() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    // Claude Code's late reminder does not make the prompt stale.
    claude.hook(AgentState::WaitingPermission, Some(PromptSignal::Reminder));
    let prompt = shown(&host).expect("Allow is offered");
    let item = host
        .notices(false, false, None)
        .into_iter()
        .find(|n| n.id == prompt.0);
    let permission = item.unwrap().permission.unwrap();
    assert_eq!(
        (permission.tool.as_str(), permission.summary.as_str()),
        ("Bash", "cargo test")
    );

    assert!(answer(&f, &host, true, prompt.clone()).ok);
    assert_eq!(f.wait_typed(1), b"1");
    let state = relock(&f.shared.state);
    let notice = state
        .notifications
        .iter()
        .find(|n| n.id == prompt.0)
        .unwrap();
    assert!(notice.resolved);
    assert!(
        notice
            .details
            .contains("Answered from iPhone Test iPhone: Allow once")
    );
    drop(state);

    assert!(stale(&answer(&f, &host, true, prompt.clone())));
    assert!(stale(&answer(&f, &host, false, prompt)));
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(f.typed(), b"1", "a second use sends nothing");
    no_enter(&f);
}

#[test]
fn deny_sends_exactly_escape() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "codex").ask_permission("k1");
    let prompt = shown(&host).unwrap();
    assert!(answer(&f, &host, false, prompt).ok);
    assert_eq!(f.wait_typed(1), ESC);
    // A deny fires no hook: the daemon closed the notice itself.
    assert!(shown(&host).is_none());
}

#[test]
fn a_menu_or_an_empty_summary_offers_deny_but_no_allow() {
    for (tool, summary, complete) in [
        ("Bash", "", true),
        ("Bash", " \n", true),
        ("ExitPlanMode", "1. Change the parser", true),
        ("exit_plan_mode", "1. Change the parser", true),
        ("AskUserQuestion", "Which database?", true),
        ("request_user_input", "Which database?", true),
        ("request_permissions", "{\"reason\":\"x\"}", true),
        // An older helper: `truncated: false`, but fields can be hidden.
        ("mcp__db__run", "select 1", false),
        ("Bash", "ls", false),
    ] {
        let f = fixture();
        let host = SharedHost(Arc::clone(&f.shared));
        let signal = PromptSignal::Open {
            key: "k1".into(),
            tool: tool.into(),
            summary: summary.into(),
            truncated: Some(false),
            complete,
            details: Vec::new(),
        };
        Agent::new(&f, "claude").hook(AgentState::WaitingPermission, Some(signal));
        let notices = host.notices(false, false, None);
        let permission = notices.iter().find_map(|n| n.permission.as_ref());
        assert!(
            permission.is_some_and(|p| p.truncated),
            "{tool}: every app version turns Allow off for `truncated`"
        );
        let prompt = shown(&host).unwrap();
        let refused = answer(&f, &host, true, prompt.clone());
        assert_eq!(refused.error.as_deref(), Some("truncated"), "{tool}");
        assert_eq!(f.typed().len(), 0);
        assert!(answer(&f, &host, false, prompt).ok, "{tool}: Deny stays");
        assert_eq!(f.wait_typed(1), ESC);
    }
}

#[test]
fn a_newer_hook_event_makes_the_prompt_stale() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    // A later event of the same run that keeps it waiting.
    claude.hook(AgentState::WaitingPermission, None);
    assert!(stale(&answer(&f, &host, true, prompt)));
    assert_eq!(f.typed().len(), 0);
}

#[test]
fn any_pty_input_after_the_event_makes_the_prompt_stale() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "claude").ask_permission("k1");
    let prompt = shown(&host).unwrap();
    // The user pressed Esc locally: no hook fires, the state still waits.
    let runtime = f.shared.runtime("s1").unwrap();
    f.shared.forward_input(&runtime, ESC).unwrap();
    assert!(shown(&host).is_none(), "Allow is no longer offered");
    assert!(stale(&answer(&f, &host, true, prompt)));
    assert_eq!(f.typed(), ESC, "nothing more was typed");
}

#[test]
fn terminal_query_replies_are_not_user_input() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "claude").ask_permission("k1");
    let runtime = f.shared.runtime("s1").unwrap();
    f.shared
        .forward_terminal_reply(&runtime, b"\x1b[1;1R")
        .unwrap();
    let prompt = shown(&host).unwrap();
    assert!(answer(&f, &host, true, prompt).ok);
}

#[test]
fn a_late_reminder_after_a_local_allow_never_reopens_the_prompt() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    // Allowed on the computer; the tool ran and ended fast.
    let runtime = f.shared.runtime("s1").unwrap();
    f.shared.forward_input(&runtime, b"1").unwrap();
    claude.hook(
        AgentState::Running,
        Some(PromptSignal::Close { key: "k1".into() }),
    );
    // Claude Code's permission notification comes about 6 s later.
    claude.hook(AgentState::WaitingPermission, Some(PromptSignal::Reminder));
    assert!(shown(&host).is_none(), "the reminder opens no prompt");
    let late = relock(&f.shared.state)
        .notifications
        .iter()
        .rfind(|n| !n.resolved && n.state == AgentState::WaitingPermission)
        .map(|n| n.id.clone())
        .expect("the reminder still raises a notice");
    assert!(stale(&answer(&f, &host, true, (late, prompt.1))));
    assert!(stale(&answer(&f, &host, true, prompt)));
    assert_eq!(f.typed(), b"1", "only the local key");
}

#[test]
fn two_open_prompts_offer_no_answer() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    claude.hook(AgentState::WaitingPermission, Some(open("k2")));
    assert!(shown(&host).is_none());
}

#[test]
fn an_unknown_agent_gets_unsupported_agent_and_nothing_is_sent() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "gemini").ask_permission("k1");
    assert!(shown(&host).is_none(), "no Allow without a key map");
    let notice = relock(&f.shared.state)
        .notifications
        .iter()
        .rfind(|n| n.state == AgentState::WaitingPermission)
        .unwrap()
        .id
        .clone();
    let response = answer(&f, &host, true, (notice, 2));
    assert_eq!(
        response.error.as_deref(),
        Some(error_code::UNSUPPORTED_AGENT)
    );
    assert_eq!(f.typed().len(), 0);
}

#[test]
fn a_reply_still_never_sends_enter() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "go\r\n".into(),
    };
    let reply = terminator_relay_proto::app::PhoneRequest { id: 1, op: reply }
        .validated()
        .unwrap()
        .op;
    assert!(ops::answer(&host, (1, reply), (false, false), ("", "")).ok);
    assert_eq!(f.wait_typed(2), b"go");
}

#[test]
fn a_waiting_permission_notice_refuses_a_text_reply() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "codex").ask_permission("k1");
    let notice = relock(&f.shared.state)
        .notifications
        .iter()
        .rfind(|n| n.state == AgentState::WaitingPermission)
        .unwrap()
        .id
        .clone();
    let reply = PhoneOp::Reply {
        notice,
        state: "waiting_permission".into(),
        text: "1".into(),
    };
    let response = ops::answer(&host, (1, reply), (false, false), ("", "Test iPhone"));
    assert!(stale(&response));
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(f.typed().is_empty(), "a text reply never answers a prompt");
    // Only the permission gate may answer it, with its fixed key.
    let prompt = shown(&host).unwrap();
    assert!(answer(&f, &host, true, prompt).ok);
    assert_eq!(f.wait_typed(1), b"1");
}

#[test]
fn a_permission_answer_never_waits_on_a_full_pty() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "codex").ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let start = std::time::Instant::now();
    assert!(answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "the relay worker must not wait for the PTY"
    );
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("permission write started");
    assert!(f.typed().is_empty(), "the key waits in the writer queue");
    unblock.open();
    assert_eq!(f.wait_typed(1), b"1");
    // The writer publishes the response after the key becomes visible.
    super::blocked_key::wait_until("the writer sends the final ok response", || {
        let out = relock(&f.shared.remote_relay.hub).take_out();
        out.iter().any(|(peer, bytes)| {
            *peer == [7; 16]
                && matches!(
                    terminator_relay_proto::app::DaemonMessage::decode(bytes),
                    Ok(terminator_relay_proto::app::DaemonMessage::Response(
                        Response {
                            id: 9,
                            ok: true,
                            ..
                        }
                    ))
                )
        })
    });
}

#[test]
fn a_queued_permission_key_is_bound_to_its_prompt() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "ok".into(),
    };
    assert!(ops::answer(&host, (1, reply), (false, false), ("", "iPhone")).ok);
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("first write started");
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    assert!(answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    // A new prompt of the same run opens before the old key is written.
    claude.hook(AgentState::WaitingPermission, Some(open("k2")));
    unblock.open();
    assert_eq!(f.wait_typed(2), b"ok");
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(f.typed(), b"ok", "the old key must not answer a new prompt");
    let out = relock(&f.shared.remote_relay.hub).take_out();
    assert!(
        out.iter().any(|(_, bytes)| matches!(
            terminator_relay_proto::app::DaemonMessage::decode(bytes),
            Ok(terminator_relay_proto::app::DaemonMessage::Response(
                Response {
                    id: 9,
                    ok: false,
                    ..
                }
            ))
        )),
        "the writer sends a stale final response"
    );
}

#[test]
fn a_full_writer_queue_rolls_back_a_permission_reservation() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "ok".into(),
    };
    assert!(ops::answer(&host, (1, reply), (false, false), ("", "iPhone")).ok);
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("first write started");
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    for _ in 0..256 {
        let job = crate::relay::terminal::Pending {
            parts: vec![b"no".to_vec()],
            device: "iPhone".into(),
            session: "s1".into(),
            expect: None,
            origin: crate::relay::terminal::Origin::Reply {
                notice: "stale".into(),
                peer: [0; 16],
                request: 0,
            },
            reserved: false,
            permission: None,
        };
        assert!(
            relock(&f.shared.remote_relay.hub)
                .enqueue(&f.shared, job)
                .is_ok(),
            "queued job"
        );
    }
    assert!(stale(&answer(&f, &host, true, prompt.clone())));
    let offered = shown(&host).expect("rollback offers the prompt again");
    assert_eq!(offered, prompt);
    unblock.open();
    assert_eq!(f.wait_typed(2), b"ok");
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(5))
        .unwrap_or_else(std::time::Instant::now);
    while relock(&f.shared.remote_relay.hub).writer_count() != 0 {
        assert!(std::time::Instant::now() < deadline, "queue did not drain");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(f.typed(), b"ok", "rolled-back key is not typed");
    assert!(answer(&f, &host, true, prompt).ok);
    assert_eq!(f.wait_typed(3), b"ok1");
}

#[test]
fn a_stopped_queued_permission_key_rolls_back_its_prompt() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "ok".into(),
    };
    assert!(ops::answer(&host, (1, reply), (false, false), ("", "iPhone")).ok);
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("first write started");
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    assert!(answer_from_peer(&f, &host, true, prompt.clone(), [7; 16]).ok);
    relock(&f.shared.remote_relay.hub).invalidate(None);
    unblock.open();
    assert_eq!(f.wait_typed(2), b"ok");
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(f.typed(), b"ok");
    let offered = shown(&host).expect("stop rolls the prompt back");
    assert_eq!(offered, prompt);
}

#[test]
fn gate_take_rollback_restores_the_prompt() {
    let mut gate = Gate::default();
    let k1 = open("k1");
    gate.on_hook(&mark(Some(&k1), true));
    let prompt = gate.permission("n", ("s", "i"), 0).unwrap();
    let ticket = gate
        .take("n", ("s", "i"), (prompt.event_seq, 0, true))
        .unwrap();
    assert!(gate.permission("n", ("s", "i"), 0).is_none());
    assert!(gate.reserved(("s", "i"), ticket.last()));
    gate.rollback("n", ("s", "i"), ticket);
    assert!(gate.permission("n", ("s", "i"), 0).is_some());
}

#[test]
fn gate_rollback_under_another_take_keeps_the_other_used() {
    // Two sessions: two open prompts in one session answer neither.
    let mut gate = Gate::default();
    let k1 = open("k1");
    let k2 = open("k2");
    gate.on_hook(&HookMark {
        session: "s",
        invocation: "one",
        state: AgentState::WaitingPermission,
        request_id: None,
        root: true,
        signal: Some(&k1),
        fresh: true,
    });
    gate.on_hook(&HookMark {
        session: "t",
        invocation: "two",
        state: AgentState::WaitingPermission,
        request_id: None,
        root: true,
        signal: Some(&k2),
        fresh: true,
    });
    let p1 = gate.permission("n1", ("s", "one"), 0).unwrap();
    let p2 = gate.permission("n2", ("t", "two"), 0).unwrap();
    let t1 = gate
        .take("n1", ("s", "one"), (p1.event_seq, 0, true))
        .unwrap();
    let t2 = gate
        .take("n2", ("t", "two"), (p2.event_seq, 0, true))
        .unwrap();
    let t2_last = t2.last();
    gate.rollback("n1", ("s", "one"), t1);
    assert!(gate.permission("n1", ("s", "one"), 0).is_some());
    assert!(gate.reserved(("t", "two"), t2_last));
    gate.rollback("n2", ("t", "two"), t2);
    assert!(!gate.reserved(("t", "two"), t2_last));
    assert!(gate.permission("n2", ("t", "two"), 0).is_some());
}

#[test]
fn gate_trim_keeps_a_reserved_run() {
    let mut gate = Gate::default();
    let k = open("k1");
    gate.on_hook(&HookMark {
        session: "s",
        invocation: "reserved",
        state: AgentState::WaitingPermission,
        request_id: None,
        root: true,
        signal: Some(&k),
        fresh: true,
    });
    let prompt = gate.permission("n1", ("s", "reserved"), 0).unwrap();
    let ticket = gate
        .take("n1", ("s", "reserved"), (prompt.event_seq, 0, true))
        .unwrap();
    let last = ticket.last();
    for n in 0..600 {
        let name = format!("other{n}");
        gate.on_hook(&HookMark {
            session: "s",
            invocation: &name,
            state: AgentState::Running,
            request_id: None,
            root: true,
            signal: None,
            fresh: true,
        });
    }
    assert!(
        gate.reserved(("s", "reserved"), last),
        "trim must keep a reserved run"
    );
}

#[test]
fn permission_write_waits_for_the_pty_lock_before_the_session_lock() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let runtime = f.shared.runtime("s1").unwrap();
    let writer = Arc::clone(&relock(&runtime).writer);
    let held = relock(&writer);
    assert!(answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let shared = Arc::clone(&f.shared);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let signal = open("k2");
        let event = HookEvent {
            protocol_version: PROTOCOL_VERSION,
            event_id: "k2-pty-event".into(),
            terminal_session_id: "s1".into(),
            agent_invocation_id: "claude:run".into(),
            agent_kind: "claude".into(),
            provider_session_id: None,
            state: AgentState::WaitingPermission,
            request_id: None,
            sequence: None,
            summary: "Needs permission".into(),
            details: String::new(),
            resume: None,
            process: None,
            usage: None,
            prompt: Some(signal),
            idle_reminder: false,
            parent_invocation_id: None,
            subagent_name: None,
            subagent_id: None,
            turn_id: None,
            question_resolved: false,
            notification_only: false,
            subagent_start: false,
        };
        let _ = tx.send(shared.handle(Request::Hook(event)).is_ok());
    });
    let hook_done = rx.recv_timeout(std::time::Duration::from_secs(1));
    drop(held);
    assert!(
        hook_done.expect("same-session hook must not wait for the PTY mutex"),
        "the hook succeeded while the permission writer waited for the PTY lock"
    );
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        f.typed().is_empty(),
        "the old key is canceled by the new hook"
    );
}

#[test]
fn a_same_session_hook_waits_for_the_permission_key_write() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    assert!(answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("permission key write started");
    let shared = Arc::clone(&f.shared);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let signal = open("k2");
        let event = HookEvent {
            protocol_version: PROTOCOL_VERSION,
            event_id: "k2-event".into(),
            terminal_session_id: "s1".into(),
            agent_invocation_id: "claude:run".into(),
            agent_kind: "claude".into(),
            provider_session_id: None,
            state: AgentState::WaitingPermission,
            request_id: None,
            sequence: None,
            summary: "Needs permission".into(),
            details: String::new(),
            resume: None,
            process: None,
            usage: None,
            prompt: Some(signal),
            idle_reminder: false,
            parent_invocation_id: None,
            subagent_name: None,
            subagent_id: None,
            turn_id: None,
            question_resolved: false,
            notification_only: false,
            subagent_start: false,
        };
        let _ = tx.send(shared.handle(Request::Hook(event)).is_ok());
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
        "same-session hook waits for the key write"
    );
    unblock.open();
    assert_eq!(f.wait_typed(1), b"1");
    assert!(
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .expect("hook finishes after the write")
    );
}

#[test]
fn permission_key_write_waits_for_the_authorization_lock() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let signer = LocalSigner::generate();
    let device = keys::device_id(&signer.public_key_bytes()).unwrap();
    let guard = f
        .shared
        .remote_relay
        .lock_device_authorization(&device)
        .unwrap();
    assert!(answer_signed(&f, &host, true, prompt, [7; 16], &signer).ok);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(
        f.typed().is_empty(),
        "the key waits for the authorization lock"
    );
    drop(guard);
    assert_eq!(f.wait_typed(1), b"1");
}

#[test]
fn a_blocked_permission_write_does_not_stall_unrelated_hooks_or_stops() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let mut other = relock(&f.shared.state).sessions[0].clone();
    other.id = "s2".into();
    relock(&f.shared.state).sessions.push(other);
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    assert!(answer_from_peer(&f, &host, true, prompt, [7; 16]).ok);
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("permission write started");
    let shared = Arc::clone(&f.shared);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let event = HookEvent {
            protocol_version: PROTOCOL_VERSION,
            event_id: "s2-hook".into(),
            terminal_session_id: "s2".into(),
            agent_invocation_id: "other:run".into(),
            agent_kind: "codex".into(),
            provider_session_id: None,
            state: AgentState::Running,
            request_id: None,
            sequence: None,
            summary: String::new(),
            details: String::new(),
            resume: None,
            process: None,
            usage: None,
            prompt: None,
            idle_reminder: false,
            parent_invocation_id: None,
            subagent_name: None,
            subagent_id: None,
            turn_id: None,
            question_resolved: false,
            notification_only: false,
            subagent_start: false,
        };
        let _ = tx.send(shared.handle(Request::Hook(event)).is_ok());
    });
    assert!(
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .expect("hook on another session stalled"),
        "the other session hook succeeded"
    );
    let shared = Arc::clone(&f.shared);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(
            shared
                .remote_relay
                .control(
                    Control::StopRemote {
                        device: Some("other".into()),
                    },
                    &super::options(),
                )
                .is_ok(),
        );
    });
    assert!(
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .expect("Stop of another device stalled"),
        "the other device Stop succeeded"
    );
    unblock.open();
    assert_eq!(f.wait_typed(1), b"1");
}

#[test]
fn a_failed_permission_key_write_restores_the_prompt() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let runtime = f.shared.runtime("s1").unwrap();
    relock(&runtime).writer = Arc::new(std::sync::Mutex::new(Box::new(FailWriter)));
    assert!(stale(&answer(&f, &host, true, prompt.clone())));
    assert_eq!(
        shown(&host),
        Some(prompt),
        "a failed write restores the prompt"
    );
}

#[test]
fn keys_are_fixed_per_agent_and_never_enter() {
    for agent in ["claude", "codex"] {
        assert_eq!(key_for(agent, true), Some(&b"1"[..]));
        assert_eq!(key_for(agent, false), Some(ESC));
    }
    assert_eq!(key_for("gemini", true), None);
}

fn spooled(kind: &str, n: u64, state: AgentState, prompt: Option<PromptSignal>) -> HookEvent {
    HookEvent {
        protocol_version: PROTOCOL_VERSION,
        event_id: format!("spool-{n}"),
        terminal_session_id: "s1".into(),
        agent_invocation_id: format!("{kind}:run"),
        agent_kind: kind.into(),
        provider_session_id: Some("p".into()),
        state,
        request_id: None,
        sequence: None,
        summary: "Needs permission".into(),
        details: String::new(),
        resume: None,
        process: None,
        usage: None,
        prompt,
        idle_reminder: false,
        parent_invocation_id: None,
        subagent_name: None,
        subagent_id: None,
        turn_id: None,
        question_resolved: false,
        notification_only: false,
        subagent_start: false,
    }
}

fn spool(f: &Fixture, event: HookEvent, token: &str, age: u64) {
    let at = now().saturating_sub(age);
    agent_workflow::spool::append(&f.shared.paths.data, event, token.into(), at).unwrap();
}

#[test]
fn a_fresh_spooled_permission_request_offers_allow_and_an_old_one_does_not() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let ask = |n| spooled("claude", n, AgentState::WaitingPermission, Some(open("k1")));
    spool(&f, ask(1), "fixture", 120);
    f.shared.drain_hook_spool();
    assert!(
        relock(&f.shared.state)
            .notifications
            .iter()
            .any(|n| n.state == AgentState::WaitingPermission && !n.resolved),
        "lifecycle still follows the spooled event"
    );
    assert!(shown(&host).is_none(), "older than 60 s: no phone Allow");

    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    spool(&f, ask(2), "fixture", 5);
    // The next hook connection drains the spool first.
    Agent::new(&f, "claude").hook(AgentState::WaitingPermission, Some(PromptSignal::Reminder));
    assert!(shown(&host).is_some());
    assert!(!agent_workflow::spool::pending(&f.shared.paths.data));
}

#[test]
fn spooled_events_need_the_token_be_newer_and_keep_other_sessions() {
    let f = fixture();
    let mut claude = Agent::new(&f, "claude");
    claude.hook(AgentState::Running, None);
    // Older than the agent's last update: changes nothing.
    spool(
        &f,
        spooled("claude", 1, AgentState::Completed, None),
        "fixture",
        30,
    );
    // A wrong token: dropped unread.
    let mut forged = spooled("codex", 2, AgentState::WaitingInput, None);
    forged.event_id = "forged".into();
    spool(&f, forged, "wrong", 0);
    // Another daemon's session: kept for its owner.
    let mut other = spooled("claude", 3, AgentState::Running, None);
    other.terminal_session_id = "elsewhere".into();
    spool(&f, other, "fixture", 0);
    f.shared.drain_hook_spool();
    let state = relock(&f.shared.state);
    let agent = |id: &str| {
        state
            .agents
            .iter()
            .find(|a| a.invocation_id == id)
            .map(|a| a.state)
    };
    assert_eq!(agent("claude:run"), Some(AgentState::Running));
    assert_eq!(agent("codex:run"), None);
    drop(state);
    let mut kept = Vec::new();
    agent_workflow::spool::drain(&f.shared.paths.data, now(), |e| {
        kept.push(e.event.terminal_session_id.clone());
        true
    })
    .unwrap();
    assert_eq!(kept, ["elsewhere"]);
}

fn mark(signal: Option<&PromptSignal>, fresh: bool) -> HookMark<'_> {
    HookMark {
        session: "s",
        invocation: "i",
        state: AgentState::Running,
        request_id: None,
        root: true,
        signal,
        fresh,
    }
}

#[test]
fn another_tools_end_does_not_close_an_open_prompt() {
    let mut gate = Gate::default();
    let k1 = open("k1");
    gate.on_hook(&mark(Some(&k1), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_some());
    // A parallel tool (or a subagent) starts and ends.
    gate.on_hook(&mark(None, true));
    let other = PromptSignal::Close { key: "k2".into() };
    gate.on_hook(&mark(Some(&other), true));
    assert_eq!(gate.open_keys("s", "i"), ["k1"]);
    // Still open, but newer events came: the phone gets no answer for it.
    assert!(gate.permission("n", ("s", "i"), 0).is_none());
    let close = PromptSignal::Close { key: "k1".into() };
    gate.on_hook(&mark(Some(&close), true));
    assert_eq!(gate.open_keys("s", "i").len(), 0);
    gate.on_hook(&mark(Some(&k1), true));
    gate.on_hook(&mark(Some(&PromptSignal::ClearAll), true));
    assert_eq!(gate.open_keys("s", "i").len(), 0);
}

#[test]
fn a_stale_spooled_request_never_opens_a_prompt() {
    let mut gate = Gate::default();
    gate.on_hook(&mark(Some(&open("k1")), false));
    assert!(gate.permission("n", ("s", "i"), 0).is_none());
}

fn spool_at(f: &Fixture, event: HookEvent, token: &str, at: u64) {
    agent_workflow::spool::append(&f.shared.paths.data, event, token.into(), at).unwrap();
}

fn raw_hook(
    event_id: &str,
    state_and_request: (AgentState, Option<&str>),
    summary: &str,
    prompt: Option<PromptSignal>,
) -> HookEvent {
    let (state, request_id) = state_and_request;
    HookEvent {
        protocol_version: PROTOCOL_VERSION,
        event_id: event_id.into(),
        terminal_session_id: "s1".into(),
        agent_invocation_id: "claude:run".into(),
        agent_kind: "claude".into(),
        provider_session_id: Some("p".into()),
        state,
        request_id: request_id.map(str::to_owned),
        sequence: None,
        summary: summary.into(),
        details: String::new(),
        resume: None,
        process: None,
        usage: None,
        prompt,
        idle_reminder: false,
        parent_invocation_id: None,
        subagent_name: None,
        subagent_id: None,
        turn_id: None,
        question_resolved: false,
        notification_only: false,
        subagent_start: false,
    }
}

fn open_named(key: &str, summary: &str) -> PromptSignal {
    PromptSignal::Open {
        key: key.into(),
        tool: "Bash".into(),
        summary: summary.into(),
        truncated: Some(false),
        complete: true,
        details: Vec::new(),
    }
}

#[test]
fn a_replayed_permission_then_stop_never_offers_allow() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let at = now().saturating_sub(5);
    spool_at(
        &f,
        spooled("claude", 1, AgentState::WaitingPermission, Some(open("k1"))),
        "fixture",
        at,
    );
    spool_at(
        &f,
        spooled(
            "claude",
            2,
            AgentState::Completed,
            Some(PromptSignal::ClearAll),
        ),
        "fixture",
        at,
    );
    f.shared.drain_hook_spool();
    assert!(shown(&host).is_none(), "the later Stop closes the prompt");
    let state = relock(&f.shared.state);
    let agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == "claude:run")
        .unwrap();
    assert_eq!(agent.state, AgentState::Completed);
    assert!(
        state
            .notifications
            .iter()
            .all(|n| n.resolved || n.state != AgentState::WaitingPermission)
    );
}

#[test]
fn a_replayed_running_then_request_keeps_both_events_in_order() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let at = now().saturating_sub(5);
    spool_at(
        &f,
        spooled("claude", 1, AgentState::Running, None),
        "fixture",
        at,
    );
    spool_at(
        &f,
        spooled("claude", 2, AgentState::WaitingPermission, Some(open("k1"))),
        "fixture",
        at,
    );
    f.shared.drain_hook_spool();
    let state = relock(&f.shared.state);
    let agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == "claude:run")
        .unwrap();
    assert_eq!(agent.state, AgentState::WaitingPermission);
    assert!(
        state
            .notifications
            .iter()
            .any(|n| n.state == AgentState::WaitingPermission && !n.resolved)
    );
    drop(state);
    assert!(shown(&host).is_some());
}

#[test]
fn a_duplicate_permission_delivery_does_not_disable_allow() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let first = raw_hook(
        "e1",
        (AgentState::WaitingPermission, Some("r1")),
        "cargo test",
        Some(open("k1")),
    );
    f.shared.handle(Request::Hook(first)).unwrap();
    let prompt = shown(&host).expect("first delivery offers Allow");
    let second = raw_hook(
        "e2",
        (AgentState::WaitingPermission, Some("r1")),
        "cargo test",
        Some(open("k1")),
    );
    f.shared.handle(Request::Hook(second)).unwrap();
    assert_eq!(
        shown(&host),
        Some(prompt),
        "an exact duplicate keeps the same prompt and Allow"
    );
    assert_eq!(
        relock(&f.shared.state)
            .notifications
            .iter()
            .filter(|n| n.state == AgentState::WaitingPermission && !n.resolved)
            .count(),
        1
    );
}

#[test]
fn conflicting_request_ids_withhold_the_phone_answer() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let first = raw_hook(
        "e1",
        (AgentState::WaitingPermission, Some("r1")),
        "cargo test",
        Some(open_named("k1", "cargo test")),
    );
    f.shared.handle(Request::Hook(first)).unwrap();
    assert!(shown(&host).is_some());
    let second = raw_hook(
        "e2",
        (AgentState::WaitingPermission, Some("r1")),
        "rm -rf build",
        Some(open_named("k2", "rm -rf build")),
    );
    f.shared.handle(Request::Hook(second)).unwrap();
    assert!(shown(&host).is_none(), "an ID conflict withholds Allow");
}

#[test]
fn another_tool_result_keeps_the_permission_notice_until_its_own_close() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    assert!(shown(&host).is_some());
    claude.hook(
        AgentState::Running,
        Some(PromptSignal::Close { key: "k2".into() }),
    );
    let state = relock(&f.shared.state);
    let notice = state
        .notifications
        .iter()
        .find(|n| n.state == AgentState::WaitingPermission)
        .unwrap()
        .clone();
    assert!(!notice.resolved, "tool B must not resolve tool A's notice");
    drop(state);
    assert!(shown(&host).is_none(), "the phone still withholds Allow");
    claude.hook(
        AgentState::Running,
        Some(PromptSignal::Close { key: "k1".into() }),
    );
    let state = relock(&f.shared.state);
    assert!(
        state
            .notifications
            .iter()
            .find(|n| n.id == notice.id)
            .unwrap()
            .resolved
    );
}

#[test]
fn a_permission_reminder_after_stop_creates_no_wait_or_phone_prompt() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.ask_permission("k1");
    claude.hook(AgentState::Completed, Some(PromptSignal::ClearAll));
    claude.hook(AgentState::WaitingPermission, Some(PromptSignal::Reminder));
    assert!(shown(&host).is_none());
    let state = relock(&f.shared.state);
    let agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == "claude:run")
        .unwrap();
    assert_eq!(agent.state, AgentState::Completed);
    assert!(
        state
            .notifications
            .iter()
            .all(|n| n.state != AgentState::WaitingPermission || n.resolved)
    );
}

fn mark_req<'a>(
    signal: Option<&'a PromptSignal>,
    request_id: Option<&'a str>,
    fresh: bool,
) -> HookMark<'a> {
    HookMark {
        session: "s",
        invocation: "i",
        state: AgentState::WaitingPermission,
        request_id,
        root: true,
        signal,
        fresh,
    }
}

#[test]
fn conflicting_request_ids_withhold_at_the_gate() {
    let mut gate = Gate::default();
    let k1 = open_named("k1", "cargo test");
    gate.on_hook(&mark_req(Some(&k1), Some("r1"), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_some());
    let k2 = open_named("k2", "rm -rf build");
    gate.on_hook(&mark_req(Some(&k2), Some("r1"), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_none());
}

#[test]
fn an_exact_duplicate_open_at_the_gate_keeps_the_first_prompt_answerable() {
    let mut gate = Gate::default();
    let k1 = open_named("k1", "cargo test");
    gate.on_hook(&mark_req(Some(&k1), Some("r1"), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_some());
    gate.on_hook(&mark_req(Some(&k1), Some("r1"), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_some());
}

#[test]
fn an_invalid_live_event_after_replay_still_publishes_the_replayed_request() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    spool(
        &f,
        spooled("claude", 1, AgentState::WaitingPermission, Some(open("k1"))),
        "fixture",
        5,
    );
    let mut invalid = raw_hook(
        "invalid",
        (AgentState::WaitingPermission, Some("r-bad")),
        "bad version",
        Some(open_named("k9", "bad version")),
    );
    invalid.protocol_version = PROTOCOL_VERSION.saturating_add(1);
    assert!(f.shared.handle(Request::Hook(invalid)).is_err());
    assert!(
        shown(&host).is_some(),
        "replayed request still reaches the phone"
    );
    assert!(
        relock(&f.shared.state)
            .notifications
            .iter()
            .any(|n| n.state == AgentState::WaitingPermission && !n.resolved)
    );
}

#[test]
fn root_turn_end_clears_child_prompt_at_the_gate() {
    let mut gate = Gate::default();
    let k1 = open_named("k1", "child tool");
    gate.on_hook(&HookMark {
        session: "s",
        invocation: "child",
        state: AgentState::WaitingPermission,
        request_id: None,
        root: false,
        signal: Some(&k1),
        fresh: true,
    });
    assert!(gate.permission("child-notice", ("s", "child"), 0).is_some());
    gate.on_hook(&HookMark {
        session: "s",
        invocation: "root",
        state: AgentState::Completed,
        request_id: None,
        root: true,
        signal: Some(&PromptSignal::ClearAll),
        fresh: true,
    });
    assert!(gate.permission("child-notice", ("s", "child"), 0).is_none());
    assert_eq!(gate.open_keys("s", "child").len(), 0);
}

#[test]
fn conflict_clears_after_its_prompt_closes() {
    let mut gate = Gate::default();
    let k1 = open_named("k1", "cargo test");
    gate.on_hook(&mark_req(Some(&k1), Some("r1"), true));
    let k2 = open_named("k2", "rm -rf build");
    gate.on_hook(&mark_req(Some(&k2), Some("r1"), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_none());
    let close = PromptSignal::Close { key: "k1".into() };
    gate.on_hook(&mark_req(Some(&close), None, true));
    let k3 = open_named("k3", "cargo check");
    gate.on_hook(&mark_req(Some(&k3), Some("r2"), true));
    assert!(gate.permission("n", ("s", "i"), 0).is_some());
}

#[test]
fn a_truncated_summary_refuses_allow_but_still_allows_deny() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.hook(AgentState::Running, None);
    claude.hook(
        AgentState::WaitingPermission,
        Some(PromptSignal::Open {
            key: "k1".into(),
            tool: "Bash".into(),
            summary: "rm -rf …".into(),
            truncated: Some(true),
            complete: true,
            details: Vec::new(),
        }),
    );
    let prompt = shown(&host).expect("Deny is offered");
    let item = host.notices(false, false, None);
    assert!(item[0].permission.as_ref().unwrap().truncated);
    let allow = answer(&f, &host, true, prompt.clone());
    assert_eq!(allow.error.as_deref(), Some(error_code::TRUNCATED));
    assert_eq!(f.typed().len(), 0);
    let deny = answer(&f, &host, false, prompt);
    assert!(deny.ok);
    assert_eq!(f.typed(), ESC);
}

#[test]
fn allow_needs_a_valid_device_signature_against_the_current_store() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    Agent::new(&f, "claude").ask_permission("k1");
    let prompt = shown(&host).unwrap();
    let op = PhoneOp::Allow {
        notice: prompt.0,
        event_seq: prompt.1,
        auth: "bm90LWEtc2ln".into(),
        details: String::new(),
    };
    let response = ops::answer(
        &host,
        (9, op),
        (false, false),
        &ops::Caller::named("Test iPhone"),
    );
    assert_eq!(response.error.as_deref(), Some(error_code::AUTH));
    assert_eq!(f.typed().len(), 0);
    // The old unsigned operation does not decode.
    let old = br#"{"id":1,"op":"allow","notice":"n1","event_seq":7}"#;
    assert!(terminator_relay_proto::app::PhoneRequest::decode(old).is_err());
}

#[test]
fn a_legacy_prompt_signal_without_truncation_proof_refuses_allow() {
    let legacy: PromptSignal = serde_json::from_value(serde_json::json!({
        "kind": "open",
        "key": "k1",
        "tool": "Bash",
        "summary": "cargo test"
    }))
    .unwrap();
    let mut gate = Gate::default();
    let mark = HookMark {
        session: "s",
        invocation: "i",
        state: AgentState::WaitingPermission,
        request_id: None,
        root: true,
        signal: Some(&legacy),
        fresh: true,
    };
    gate.on_hook(&mark);
    let shown = gate.permission("n", ("s", "i"), 0).unwrap();
    assert!(shown.truncated);
    assert!(!shown.summary.contains('\u{202e}'));
    assert!(matches!(
        gate.take("n", ("s", "i"), (shown.event_seq, 0, true)),
        Err(Closed::Truncated)
    ));
    assert!(
        gate.take("n", ("s", "i"), (shown.event_seq, 0, false))
            .is_ok()
    );
}

#[test]
fn the_daemon_gate_sanitizes_and_bounds_prompt_fields() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let mut claude = Agent::new(&f, "claude");
    claude.hook(AgentState::Running, None);
    claude.hook(
        AgentState::WaitingPermission,
        Some(PromptSignal::Open {
            key: "k1".into(),
            tool: "Ba\u{202e}sh".into(),
            summary: format!("rm -rf {}", "x".repeat(400)),
            truncated: Some(false),
            complete: true,
            details: Vec::new(),
        }),
    );
    let prompt = shown(&host).expect("Deny remains available");
    let items = host.notices(false, false, None);
    let permission = items[0].permission.as_ref().unwrap();
    assert_eq!(permission.tool, "Bash");
    assert!(!permission.summary.contains('\u{202e}'));
    assert!(
        permission.summary.chars().count() <= terminator_core::remote_relay::prompt::MAX_SUMMARY
    );
    assert!(permission.truncated);
    let allow = answer(&f, &host, true, prompt.clone());
    assert_eq!(allow.error.as_deref(), Some(error_code::TRUNCATED));
    assert_eq!(f.typed().len(), 0);
    let deny = answer(&f, &host, false, prompt);
    assert!(deny.ok);
    assert_eq!(f.typed(), ESC);
}

#[test]
fn a_deferred_permission_answer_finishes_budget_and_audit_from_the_writer() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let room = relay.room().to_owned();
    let h = phone.transport.handshake_hash().to_vec();
    let mut claude = Agent::new(&f, "claude");
    claude.hook(AgentState::Running, None);
    claude.hook(AgentState::WaitingPermission, Some(open("k1")));
    let prompt = shown(&host).expect("prompt");
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let auth = PermissionAuth {
        notice: &prompt.0,
        event_seq: prompt.1,
        allow: true,
    }
    .sign(&key, &room, &h)
    .unwrap();
    let op = PhoneOp::Allow {
        notice: prompt.0.clone(),
        event_seq: prompt.1,
        auth,
        details: String::new(),
    };
    let c = ctx(&f, &host, 0);
    let reply = phone.ask(&mut relay, (&mut engine, &c), op);
    assert!(reply.is_empty(), "deferred, not answered yet: {reply:?}");
    started
        .recv_timeout(Duration::from_secs(5))
        .expect("the permission write started");
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(log.contains("\"detail\":\"queued\""), "{log}");
    assert_eq!(f.typed().len(), 0);
    unblock.open();
    assert_eq!(f.wait_typed(1), b"1");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut responses = Vec::new();
    while responses.is_empty() && Instant::now() < deadline {
        engine.tick(&c);
        relay.pump(&mut engine, &c);
        responses = phone.messages(&mut relay);
        if responses.is_empty() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert!(
        responses
            .iter()
            .any(|message| matches!(message, DaemonMessage::Response(Response { ok: true, .. }))),
        "{responses:?}"
    );
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    let allow_lines: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("\"event\":\"allow\""))
        .collect();
    assert!(allow_lines.len() >= 2, "{log}");
    let last: serde_json::Value = serde_json::from_str(allow_lines.last().unwrap()).unwrap();
    let detail = last["detail"].as_str().unwrap();
    assert!(detail.contains("bytes"), "{last}");
    assert!(!detail.contains("queued"), "{last}");
}

#[test]
fn a_deferred_reply_writer_failure_sends_stale_and_audits_final_result() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let c = ctx(&f, &host, 0);
    let runtime = f.shared.runtime("s1").unwrap();
    relock(&runtime).writer = Arc::new(std::sync::Mutex::new(Box::new(FailWriter)));
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "not typed".into(),
    };
    let immediate = phone.ask(&mut relay, (&mut engine, &c), reply);
    assert!(immediate.is_empty(), "reply is deferred: {immediate:?}");
    let response = wait_response(&mut phone, &mut relay, &mut engine, &c);
    assert!(!response.ok, "{response:?}");
    assert_eq!(response.error.as_deref(), Some(error_code::STALE));
    assert_eq!(f.typed().len(), 0);
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(log.contains("\"detail\":\"queued\""), "{log}");
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("\"event\":\"reply\""))
        .collect();
    assert!(lines.len() >= 2, "{log}");
    let last: serde_json::Value = serde_json::from_str(lines.last().unwrap()).unwrap();
    assert_eq!(last["detail"], error_code::STALE, "{last}");
}

#[test]
fn a_deferred_permission_write_failure_audits_final_stale_result() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let room = relay.room().to_owned();
    let h = phone.transport.handshake_hash().to_vec();
    let mut claude = Agent::new(&f, "claude");
    claude.hook(AgentState::Running, None);
    claude.hook(AgentState::WaitingPermission, Some(open("k1")));
    let prompt = shown(&host).expect("prompt");
    let runtime = f.shared.runtime("s1").unwrap();
    relock(&runtime).writer = Arc::new(std::sync::Mutex::new(Box::new(FailWriter)));
    let auth = PermissionAuth {
        notice: &prompt.0,
        event_seq: prompt.1,
        allow: true,
    }
    .sign(&key, &room, &h)
    .unwrap();
    let op = PhoneOp::Allow {
        notice: prompt.0.clone(),
        event_seq: prompt.1,
        auth,
        details: String::new(),
    };
    let c = ctx(&f, &host, 0);
    let immediate = phone.ask(&mut relay, (&mut engine, &c), op);
    assert!(
        immediate.is_empty(),
        "permission is deferred: {immediate:?}"
    );
    let response = wait_response(&mut phone, &mut relay, &mut engine, &c);
    assert!(!response.ok, "{response:?}");
    assert_eq!(response.error.as_deref(), Some(error_code::STALE));
    assert_eq!(f.typed().len(), 0);
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(log.contains("\"detail\":\"queued\""), "{log}");
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("\"event\":\"allow\""))
        .collect();
    assert!(lines.len() >= 2, "{log}");
    let last: serde_json::Value = serde_json::from_str(lines.last().unwrap()).unwrap();
    assert_eq!(last["detail"], error_code::STALE, "{last}");
}

#[test]
fn a_deferred_allow_response_survives_the_notice_scan_tick() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let room = relay.room().to_owned();
    let h = phone.transport.handshake_hash().to_vec();
    let mut claude = Agent::new(&f, "claude");
    claude.hook(AgentState::Running, None);
    claude.hook(AgentState::WaitingPermission, Some(open("k1")));
    let prompt = shown(&host).expect("prompt");
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let auth = PermissionAuth {
        notice: &prompt.0,
        event_seq: prompt.1,
        allow: true,
    }
    .sign(&key, &room, &h)
    .unwrap();
    let op = PhoneOp::Allow {
        notice: prompt.0.clone(),
        event_seq: prompt.1,
        auth,
        details: String::new(),
    };
    let c = ctx(&f, &host, 0);
    let reply = phone.ask(&mut relay, (&mut engine, &c), op);
    assert!(reply.is_empty(), "permission is deferred: {reply:?}");
    started
        .recv_timeout(Duration::from_secs(5))
        .expect("the permission write started");
    unblock.open();
    assert_eq!(f.wait_typed(1), b"1");
    // Wait until the writer queues its final response in the hub outbox.
    let deadline = Instant::now() + Duration::from_secs(5);
    while relock(&f.shared.remote_relay.hub).out_len() == 0 {
        assert!(Instant::now() < deadline, "writer queued no response");
        std::thread::sleep(Duration::from_millis(5));
    }
    let late = ctx(&f, &host, 5_000);
    engine.tick(&late);
    relay.pump(&mut engine, &late);
    let messages = phone.messages(&mut relay);
    let response = messages
        .into_iter()
        .find_map(|message| match message {
            DaemonMessage::Response(response) => Some(response),
            DaemonMessage::Event(_) => None,
        })
        .expect("the deferred response was lost by the notice scan");
    assert!(response.ok, "{response:?}");
    assert_eq!(response.id, 1);
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    let allow_lines: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("\"event\":\"allow\""))
        .collect();
    assert!(allow_lines.len() >= 2, "{log}");
    let last: serde_json::Value = serde_json::from_str(allow_lines.last().unwrap()).unwrap();
    let detail = last["detail"].as_str().unwrap();
    assert!(detail.contains("bytes"), "{last}");
    assert!(!detail.contains("queued"), "{last}");
}

#[test]
fn notice_probes_leave_pending_hub_frames_for_the_next_tick() {
    for op in [
        GatewayOp::HasStream { stream: 7 },
        GatewayOp::Phone {
            id: 0,
            op: PhoneOp::List,
        },
    ] {
        let f = fixture();
        let shared = Arc::clone(&f.shared);
        relock(&shared.state).settings.remote_relay.enabled = true;
        let pending = GatewayOut {
            peer: [7; 16],
            plain: b"pending-frame".to_vec(),
        };
        relock(&shared.remote_relay.hub).requeue_out(vec![pending]);
        let call = GatewayCall {
            caller: Default::default(),
            include_text: false,
            terminal: false,
            room: String::new(),
            now_ms: 0,
            deadline_ms: 0,
            preferred_stream: None,
            op: op.clone(),
        };
        let reply = crate::relay::bridge::handle(&shared, call).unwrap();
        if matches!(
            &op,
            GatewayOp::Phone {
                op: PhoneOp::List,
                ..
            }
        ) {
            assert!(
                reply.response.as_ref().is_some_and(|response| response.ok),
                "{op:?} failed: {:?}",
                reply.response
            );
        }
        assert!(reply.out.is_empty(), "{op:?} returned a drained reply");
        let left = relock(&shared.remote_relay.hub).take_out();
        assert_eq!(left.len(), 1, "{op:?} drained the hub outbox");
        assert_eq!(
            (left[0].0, left[0].1.as_slice()),
            ([7; 16], b"pending-frame".as_slice())
        );
    }
}

#[test]
fn requeue_out_keeps_fifo_order_and_never_evicts_existing_frames() {
    let frame = |n: u32| GatewayOut {
        peer: [7; 16],
        plain: n.to_be_bytes().to_vec(),
    };
    let mut hub = crate::relay::terminal::Hub::default();
    hub.requeue_out(vec![frame(1), frame(2)]);
    hub.requeue_out(vec![frame(3), frame(4)]);
    assert_eq!(hub.out_len(), 4);
    let order: Vec<u32> = hub
        .take_out()
        .into_iter()
        .map(|(_, plain)| u32::from_be_bytes(plain.try_into().unwrap()))
        .collect();
    assert_eq!(order, [3, 4, 1, 2]);

    // MAX_OUT frames already queued: newer output is neither added nor
    // allowed to evict existing frames.
    hub.requeue_out((0..4096).map(frame).collect());
    assert_eq!(hub.out_len(), 4096);
    hub.requeue_out(vec![frame(9999)]);
    assert_eq!(hub.out_len(), 4096);
    let kept = hub.take_out();
    assert_eq!(kept.len(), 4096);
    assert!(kept.iter().all(|(peer, _)| *peer == [7; 16]));
    assert_eq!(
        kept.first().map(|(_, plain)| plain.as_slice()),
        Some(0u32.to_be_bytes().as_slice())
    );
    assert_eq!(
        kept.last().map(|(_, plain)| plain.as_slice()),
        Some(4095u32.to_be_bytes().as_slice())
    );
}

#[test]
fn an_open_subagent_prompt_closes_the_root_prompt_to_the_phone() {
    let mut gate = Gate::default();
    let mark = |invocation, root, signal| HookMark {
        session: "s",
        invocation,
        state: AgentState::WaitingPermission,
        request_id: None,
        root,
        signal: Some(signal),
        fresh: true,
    };
    let root = open("root");
    gate.on_hook(&mark("root", true, &root));
    let shown = gate.permission("n", ("s", "root"), 0).unwrap();
    let child = open("child");
    gate.on_hook(&mark("child", false, &child));
    assert!(
        gate.permission("n", ("s", "root"), 0).is_none(),
        "the child's dialog may be in front of the root's"
    );
    assert_eq!(
        gate.take("n", ("s", "root"), (shown.event_seq, 0, true))
            .err(),
        Some(Closed::Stale)
    );
    let close = PromptSignal::Close {
        key: "child".into(),
    };
    gate.on_hook(&mark("child", false, &close));
    assert!(
        gate.permission("n", ("s", "root"), 0).is_some(),
        "the root prompt answers again once the child's closes"
    );
}
