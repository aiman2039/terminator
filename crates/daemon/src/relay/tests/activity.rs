//! Session card activity in `hosts_info`: the agent step (View or Full
//! control with notice text allowed; never screen content), the last
//! change time and the turns completed today.
use super::terminal::{response, rig};
use crate::server::relock;
use terminator_core::remote_relay::Scope;
use terminator_core::{AgentState, HookEvent, PROTOCOL_VERSION, Request};
use terminator_relay_proto::app::PhoneOp;
use terminator_relay_proto::term::HostsInfo;

fn hook(id: &str, state: AgentState) -> HookEvent {
    HookEvent {
        protocol_version: PROTOCOL_VERSION,
        event_id: id.into(),
        terminal_session_id: "s1".into(),
        agent_invocation_id: "a2".into(),
        agent_kind: "claude".into(),
        provider_session_id: None,
        state,
        request_id: None,
        sequence: None,
        summary: "Refactored the parser\nand more".into(),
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
    }
}

fn hosts(r: &mut super::terminal::Rig) -> HostsInfo {
    *response(&r.ask(PhoneOp::HostsInfo)).hosts.clone().unwrap()
}

/// A View rig with notice text on in settings and in the engine context.
fn text_rig() -> super::terminal::Rig {
    let mut r = rig(Scope::View, true);
    relock(&r.f.shared.state).settings.remote_relay.include_text = true;
    r.include_text = true;
    r
}

#[test]
fn hosts_info_carries_the_agent_step_update_time_and_done_today() {
    let mut r = text_rig();
    let info = hosts(&mut r);
    // The waiting agent's notice is its step.
    assert_eq!(
        info.sessions[0].activity.as_deref(),
        Some("private question")
    );
    assert_eq!(info.sessions[0].updated_at, Some(1));
    assert_eq!(info.done_today, Some(0));

    let before = terminator_core::now();
    r.output(b"\r\ncargo test secret\r\n");
    let shared = std::sync::Arc::clone(&r.f.shared);
    shared
        .handle(Request::Hook(hook("e1", AgentState::Running)))
        .unwrap();
    let info = hosts(&mut r);
    let session = &info.sessions[0];
    assert_eq!(session.agent_state.as_deref(), Some("running"));
    // A running agent has no step text, and the screen is never read.
    assert_eq!(session.activity, None);
    assert!(session.updated_at.unwrap() >= before);

    shared
        .handle(Request::Hook(hook("e2", AgentState::Completed)))
        .unwrap();
    let info = hosts(&mut r);
    assert_eq!(info.done_today, Some(1));
    assert_eq!(
        info.sessions[0].activity.as_deref(),
        Some("Refactored the parser")
    );
    // A repeated completion without a new turn counts nothing.
    shared
        .handle(Request::Hook(hook("e3", AgentState::Completed)))
        .unwrap();
    assert_eq!(hosts(&mut r).done_today, Some(1));
}

#[test]
fn activity_needs_view_scope_and_notice_text() {
    let mut r = rig(Scope::View, true);
    // Notice text off (the default, or `disable_notice_text` policy).
    assert!(hosts(&mut r).sessions.iter().all(|s| s.activity.is_none()));
    let host =
        |scope, text| crate::relay::terminal::host::hosts_info(&r.f.shared, (scope, text), &[]);
    assert!(
        host(Scope::Notices, true)
            .sessions
            .iter()
            .all(|s| s.activity.is_none())
    );
    assert!(
        host(Scope::Control, false)
            .sessions
            .iter()
            .all(|s| s.activity.is_none())
    );
    assert!(
        host(Scope::Control, true)
            .sessions
            .iter()
            .any(|s| s.activity.is_some())
    );
}
