//! Allow and deny from the iPhone (`permission-reply-v1`): one fixed key,
//! only while the hook-reported prompt is provably the one the phone shows.
use super::{Fixture, fixture};
use crate::relay::gate::{Gate, HookMark, key_for};
use crate::relay::ops::{self, Host, SharedHost};
use crate::server::relock;
use std::sync::Arc;
use terminator_core::remote_relay::PromptSignal;
use terminator_core::*;
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{PermissionAuth, PhoneOp, Response, error_code};
use terminator_relay_proto::control::DeviceEntry;
use terminator_relay_proto::keys;

const ESC: &[u8] = b"\x1b";

struct Agent<'a> {
    f: &'a Fixture,
    kind: &'a str,
    next: u64,
}

impl<'a> Agent<'a> {
    fn new(f: &'a Fixture, kind: &'a str) -> Self {
        Self { f, kind, next: 0 }
    }

    fn hook(&mut self, state: AgentState, prompt: Option<PromptSignal>) {
        self.next = self.next.saturating_add(1);
        let event = HookEvent {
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
        };
        self.f.shared.handle(Request::Hook(event)).unwrap();
    }

    fn ask_permission(&mut self, key: &str) {
        self.hook(AgentState::Running, None); // PreToolUse
        self.hook(AgentState::WaitingPermission, Some(open(key)));
    }
}

fn open(key: &str) -> PromptSignal {
    PromptSignal::Open {
        key: key.into(),
        tool: "Bash".into(),
        summary: "cargo test".into(),
        truncated: false,
    }
}

/// The notice the phone shows with Allow/Deny: `(notice, event_seq)`.
fn shown(host: &SharedHost) -> Option<(String, u64)> {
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
    let signer = LocalSigner::generate();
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
    .sign(&signer, &room, &H)
    .unwrap();
    let op = if allow {
        PhoneOp::Allow {
            notice,
            event_seq,
            auth,
        }
    } else {
        PhoneOp::Deny {
            notice,
            event_seq,
            auth,
        }
    };
    let caller = ops::Caller {
        peer: [0; 16],
        device: &device,
        name: "Test iPhone",
        h: &H,
        room: &room,
    };
    ops::answer(host, (9, op), (false, false), &caller)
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
    assert_eq!(f.typed(), b"1");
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
    assert_eq!(f.typed(), ESC);
    // A deny fires no hook: the daemon closed the notice itself.
    assert!(shown(&host).is_none());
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
    assert!(f.typed().is_empty());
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
    assert!(f.typed().is_empty());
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
    assert!(ops::answer(&host, (1, reply), (false, false), &ops::Caller::named(""),).ok);
    assert_eq!(f.typed(), b"go");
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
    assert!(gate.open_keys("s", "i").is_empty());
    gate.on_hook(&mark(Some(&k1), true));
    gate.on_hook(&mark(Some(&PromptSignal::ClearAll), true));
    assert!(gate.open_keys("s", "i").is_empty());
}

#[test]
fn a_stale_spooled_request_never_opens_a_prompt() {
    let mut gate = Gate::default();
    gate.on_hook(&mark(Some(&open("k1")), false));
    assert!(gate.permission("n", ("s", "i"), 0).is_none());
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
            truncated: true,
        }),
    );
    let prompt = shown(&host).expect("Deny is offered");
    let item = host.notices(false, false, None);
    assert!(item[0].permission.as_ref().unwrap().truncated);
    let allow = answer(&f, &host, true, prompt.clone());
    assert_eq!(allow.error.as_deref(), Some(error_code::TRUNCATED));
    assert!(f.typed().is_empty());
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
    };
    let response = ops::answer(
        &host,
        (9, op),
        (false, false),
        &ops::Caller::named("Test iPhone"),
    );
    assert_eq!(response.error.as_deref(), Some(error_code::AUTH));
    assert!(f.typed().is_empty());
    // The old unsigned operation does not decode.
    let old = br#"{"id":1,"op":"allow","notice":"n1","event_seq":7}"#;
    assert!(terminator_relay_proto::app::PhoneRequest::decode(old).is_err());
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
    }
}

fn open_named(key: &str, summary: &str) -> PromptSignal {
    PromptSignal::Open {
        key: key.into(),
        tool: "Bash".into(),
        summary: summary.into(),
        truncated: false,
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
    assert!(gate.open_keys("s", "child").is_empty());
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
