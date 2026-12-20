//! Claude Code subagent event order as the hook helper delivers it: child
//! events carry the root invocation, the root as parent, and `agent_id`.
use super::*;
use crate::remote_relay::PromptSignal;
use crate::tests::setup;

const ROOT: &str = "claude:p:conv";

fn hook(n: &str, state: AgentState, child: Option<&str>) -> HookEvent {
    let mut e = crate::tests::event(0, state);
    e.event_id = n.into();
    e.agent_invocation_id = ROOT.into();
    e.agent_kind = "claude".into();
    e.request_id = None;
    e.sequence = None;
    e.summary = state.label().into();
    e.parent_invocation_id = child.map(|_| ROOT.into());
    e.subagent_id = child.map(str::to_owned);
    e.subagent_name = child.map(|_| "general-purpose".into());
    e
}

fn child_state(state: &State, id: &str) -> AgentState {
    let invocation = format!("{ROOT}:sub:{id}");
    state
        .agents
        .iter()
        .find(|a| a.invocation_id == invocation)
        .map(|a| a.state)
        .unwrap()
}

fn root_state(state: &State) -> AgentState {
    state
        .agents
        .iter()
        .find(|a| a.invocation_id == ROOT)
        .map(|a| a.state)
        .unwrap()
}

fn tool(n: &str, child: &str) -> HookEvent {
    let mut e = hook(n, AgentState::Running, Some(child));
    e.prompt = Some(PromptSignal::Close { key: "k".into() });
    e
}

fn start(n: &str, child: &str) -> HookEvent {
    let mut e = hook(n, AgentState::Running, Some(child));
    e.subagent_start = true;
    e
}

#[test]
fn subagent_stop_ends_the_child_and_a_late_tool_event_does_not_reopen_it() {
    let mut state = setup();
    let mut prompt = hook("ups", AgentState::Running, None);
    prompt.prompt = Some(PromptSignal::ClearAll);
    state.apply_hook(prompt).unwrap();
    state.apply_hook(start("start", "a1")).unwrap();
    state
        .apply_hook(hook("pre", AgentState::Running, Some("a1")))
        .unwrap();
    state.apply_hook(tool("post", "a1")).unwrap();
    let stop = hook("sub-stop", AgentState::Completed, Some("a1"));
    assert!(state.apply_hook(stop).unwrap().is_none(), "child is quiet");
    assert_eq!(child_state(&state, "a1"), AgentState::Completed);
    // A PostToolUse delivered after SubagentStop is late.
    assert!(state.apply_hook(tool("late", "a1")).unwrap().is_none());
    assert_eq!(child_state(&state, "a1"), AgentState::Completed);
    let notice = state
        .apply_hook(hook("stop", AgentState::Completed, None))
        .unwrap();
    assert!(
        notice.is_some(),
        "root Stop raises the turn-finished notice"
    );
    assert_eq!(root_state(&state), AgentState::Completed);
}

#[test]
fn subagent_start_reopens_an_ended_child() {
    let mut state = setup();
    state
        .apply_hook(hook("ups", AgentState::Running, None))
        .unwrap();
    state.apply_hook(start("start", "a1")).unwrap();
    state
        .apply_hook(hook("sub-stop", AgentState::Completed, Some("a1")))
        .unwrap();
    state.apply_hook(start("again", "a1")).unwrap();
    assert_eq!(child_state(&state, "a1"), AgentState::Running);
}

#[test]
fn a_working_background_child_keeps_the_root_stop_quiet() {
    let mut state = setup();
    state
        .apply_hook(hook("ups", AgentState::Running, None))
        .unwrap();
    state.apply_hook(start("start", "bg")).unwrap();
    let stop = hook("stop", AgentState::Completed, None);
    assert!(state.apply_hook(stop).unwrap().is_none());
    assert_eq!(root_state(&state), AgentState::Completed);
    assert_eq!(child_state(&state, "bg"), AgentState::Running);
}

#[test]
fn a_child_whose_stop_was_lost_no_longer_silences_the_root() {
    let mut state = setup();
    state
        .apply_hook(hook("ups", AgentState::Running, None))
        .unwrap();
    // Older installs had no SubagentStop: the child is seen only through tools.
    state
        .apply_hook(hook("pre", AgentState::Running, Some("old")))
        .unwrap();
    state.apply_hook(tool("post", "old")).unwrap();
    state.apply_hook(tool("fresh", "new")).unwrap();
    // A record left running hours ago (a live daemon before this fix).
    for a in &mut state.agents {
        if a.invocation_id.ends_with(":sub:old") {
            a.updated = a.updated.saturating_sub(STALE_CHILD_SECS + 3600);
        }
    }
    assert!(
        state
            .apply_hook(hook("stop", AgentState::Completed, None))
            .unwrap()
            .is_none(),
        "a recently active child still holds the root"
    );
    for a in &mut state.agents {
        if a.invocation_id.ends_with(":sub:new") {
            a.updated = a.updated.saturating_sub(STALE_CHILD_SECS);
        }
    }
    assert_eq!(child_state(&state, "old"), AgentState::Completed);
    state
        .apply_hook(hook("ups2", AgentState::Running, None))
        .unwrap();
    let notice = state
        .apply_hook(hook("stop2", AgentState::Completed, None))
        .unwrap();
    assert!(notice.is_some(), "stale children never hold the root");
    assert_eq!(child_state(&state, "new"), AgentState::Completed);
    assert_eq!(root_state(&state), AgentState::Completed);
}

#[test]
fn root_session_end_ends_every_child() {
    let mut state = setup();
    state
        .apply_hook(hook("ups", AgentState::Running, None))
        .unwrap();
    state.apply_hook(start("start", "a1")).unwrap();
    state
        .apply_hook(hook("end", AgentState::Stopped, None))
        .unwrap();
    assert_eq!(child_state(&state, "a1"), AgentState::Completed);
}
