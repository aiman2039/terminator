use super::*;

#[test]
#[cfg(unix)]
fn shell_preference_skips_missing_and_nonexecutable_files() {
    let dir = tempfile::tempdir().unwrap();
    let paths = vec![dir.path().to_path_buf()];
    let choose = || {
        ["zsh", "bash", "sh"]
            .into_iter()
            .find_map(|name| find_executable_in(name, &paths))
    };
    assert!(choose().is_none());
    for name in ["sh", "bash", "zsh"] {
        let p = dir.path().join(name);
        fs::write(&p, b"#!/bin/sh\n").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(choose(), Some(p));
    }
    fs::set_permissions(dir.path().join("zsh"), fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(choose(), Some(dir.path().join("bash")));
    fs::remove_file(dir.path().join("bash")).unwrap();
    assert_eq!(choose(), Some(dir.path().join("sh")));
}

#[test]
fn bundled_names_already_carry_the_platform_suffix() {
    for name in bundled_exes() {
        assert_eq!(exe_name(&name), name);
        assert_eq!(
            sibling_exe(Path::new("/tmp/terminator"), &name),
            Path::new("/tmp/terminator").with_file_name(&name)
        );
    }
}

#[test]
#[cfg(windows)]
fn windows_lookup_finds_bare_names_with_executable_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let paths = vec![dir.path().to_path_buf()];
    assert!(find_executable_in("nvim", &paths).is_none());
    std::fs::write(dir.path().join("nvim.exe"), b"fixture").unwrap();
    assert_eq!(
        find_executable_in("nvim", &paths).map(|path| path.canonicalize().unwrap()),
        Some(dir.path().join("nvim.exe").canonicalize().unwrap())
    );
    assert_eq!(
        find_executable_in("nvim.exe", &paths),
        Some(dir.path().join("nvim.exe"))
    );
}

/// Keep Unix socket paths short; Windows uses the system temporary directory.
pub(crate) fn tempdir(prefix: &str) -> tempfile::TempDir {
    #[cfg(unix)]
    let root = PathBuf::from("/tmp");
    #[cfg(not(unix))]
    let root = std::env::temp_dir();
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(root)
        .unwrap()
}

pub(crate) fn setup() -> State {
    let mut s = State::default();
    s.sessions.push(Session {
        remote: None,
        review: false,
        id: "s".into(),
        project_id: "p".into(),
        label: "shell".into(),
        cwd: "/tmp".into(),
        kind: SessionKind::Shell,
        file: None,
        lifecycle: Lifecycle::Running,
        created: 0,
        exit_code: None,
        rows: 24,
        cols: 80,
        generation: id(),
        pid: None,
        truncated: false,
        cwd_confirmed: true,
    });
    s
}

#[test]
fn terminal_notifications_never_create_or_change_agents_and_are_bounded() {
    let mut state = setup();
    state
        .terminal_notice("s", "Terminal title", "permission needed")
        .unwrap();
    assert!(state.agents.is_empty());
    assert!(state.notifications.is_empty());
    assert!(
        state
            .terminal_notice("s", "Terminal title", "permission needed")
            .unwrap()
            .is_none()
    );
    assert!(state.terminal_notice("missing", "test", "test").is_err());
    for i in 0..200 {
        state
            .terminal_notice("s", &format!("{i}"), "hello")
            .unwrap();
    }
    assert_eq!(state.terminal_notices.len(), 128);
}
#[test]
fn quota_notices_reach_the_inbox_without_the_terminal_notice_setting() {
    let mut state = setup();
    state.settings.terminal_notifications = false;
    assert!(state.terminal_notice("s", "t", "b").unwrap().is_none());
    let id = state
        .quota_notice("s", "Claude Code: 5h limit reached")
        .unwrap();
    assert!(id.is_some());
    assert!(state.agents.is_empty() && state.notifications.is_empty());
    assert!(state.quota_notice("missing", "x").is_err());
}
pub(crate) fn event(n: u64, state: AgentState) -> HookEvent {
    HookEvent {
        protocol_version: 1,
        event_id: format!("e{n}"),
        terminal_session_id: "s".into(),
        agent_invocation_id: "a".into(),
        agent_kind: "custom".into(),
        provider_session_id: None,
        state,
        request_id: Some("req".into()),
        sequence: Some(n),
        summary: "Need input".into(),
        details: String::new(),
        resume: None,
        process: None,
        usage: None,
        prompt: None,
    }
}

#[test]
fn hook_usage_is_kept_per_agent_and_never_changes_lifecycle() {
    use crate::agent_workflow::AgentUsage;
    let mut state = setup();
    let mut first = event(1, AgentState::Running);
    first.usage = AgentUsage::new(Some("model-a"), Some("plan"));
    state.apply_hook(first).unwrap();
    let mut second = event(2, AgentState::Running);
    second.usage = AgentUsage::new(None, Some("acceptEdits"));
    state.apply_hook(second).unwrap();
    let usage = &state.agent_usage["a"];
    assert_eq!(usage.model.as_deref(), Some("model-a"));
    assert_eq!(usage.permission_mode.as_deref(), Some("acceptEdits"));
    assert_eq!(state.agents[0].state, AgentState::Running);
}

#[test]
fn statusline_model_updates_usage_without_changing_state() {
    use crate::agent_workflow::AgentUsage;
    let mut state = setup();
    let mut start = event(1, AgentState::WaitingInput);
    start.usage = AgentUsage::new(Some("model-a"), Some("plan"));
    state.apply_hook(start).unwrap();
    let agents = state.agents.clone();
    let notifications = format!("{:?}", state.notifications);
    let terminal_notices = state.terminal_notices.len();
    let presence = state.presence.len();
    let recent = state.recent_events.clone();
    // A usage-only event says Completed; the daemon ignores that state.
    let mut usage = event(9, AgentState::Completed);
    usage.event_id = "statusline".into();
    usage.request_id = None;
    usage.usage = AgentUsage::new(Some("model-b"), None);
    assert!(state.apply_hook_usage(&usage).unwrap());
    let kept = &state.agent_usage["a"];
    assert_eq!(kept.model.as_deref(), Some("model-b"));
    assert_eq!(kept.permission_mode.as_deref(), Some("plan"));
    assert_eq!(
        state.agents, agents,
        "lifecycle, sequence and time unchanged"
    );
    assert_eq!(format!("{:?}", state.notifications), notifications);
    assert_eq!(state.terminal_notices.len(), terminal_notices);
    assert_eq!(state.presence.len(), presence);
    assert_eq!(state.recent_events, recent);
    // The same model again changes nothing.
    let revision = state.revision;
    assert!(!state.apply_hook_usage(&usage).unwrap());
    assert_eq!(state.revision, revision);
    // Never creates an agent, and a stopped agent keeps its usage.
    let mut other = usage.clone();
    other.agent_invocation_id = "unknown".into();
    assert!(matches!(
        state.apply_hook_usage(&other),
        Err(StateError::UnknownAgent { .. })
    ));
    assert_eq!(state.agents.len(), 1);
    state.apply_hook(event(10, AgentState::Stopped)).unwrap();
    usage.usage = AgentUsage::new(Some("model-c"), None);
    assert!(state.apply_hook_usage(&usage).is_err());
    assert_eq!(state.agent_usage["a"].model.as_deref(), Some("model-b"));
}

#[test]
fn ntfy_eligible_notifications_suppress_duplicate_and_stale_hooks() {
    let mut state = setup();
    state.settings.ntfy_enabled = true;
    state.settings.ntfy_channel = "fixture".into();
    assert!(
        state
            .apply_hook(event(2, AgentState::WaitingInput))
            .unwrap()
            .is_some()
    );
    assert!(
        state
            .apply_hook(event(2, AgentState::WaitingInput))
            .unwrap()
            .is_none()
    );
    assert!(
        state
            .apply_hook(event(1, AgentState::Completed))
            .unwrap()
            .is_none()
    );
    assert!(
        state
            .apply_hook(event(3, AgentState::WaitingInput))
            .unwrap()
            .is_none()
    );
    assert!(
        state
            .apply_hook(event(4, AgentState::Completed))
            .unwrap()
            .is_some()
    );
}

#[test]
fn dismissal_does_not_resume_agent() {
    let mut s = setup();
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    s.focus("s");
    assert!(s.notifications[0].dismissed);
    assert_eq!(s.agents[0].state, AgentState::WaitingInput);
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    assert_eq!(s.notifications.len(), 1);
}

#[test]
fn focus_under_on_focus_still_dismisses_and_marks_read() {
    let mut s = setup();
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    s.focus("s");
    let n = &s.notifications[0];
    assert!(n.dismissed && n.read && !n.resolved);
}

#[test]
fn focus_under_on_resolve_leaves_the_notice_pending() {
    let mut s = setup();
    s.settings.dismissal = Dismissal::OnResolve;
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    s.focus("s");
    let n = &s.notifications[0];
    assert!(!n.dismissed && !n.read && !n.resolved);
}

#[test]
fn an_interrupt_resolves_the_runs_open_prompt() {
    let mut s = setup();
    s.apply_hook(event(1, AgentState::WaitingPermission))
        .unwrap()
        .unwrap();
    let mut interrupt = event(2, AgentState::Unknown);
    interrupt.prompt = Some(crate::remote_relay::PromptSignal::ClearAll);
    s.apply_hook(interrupt).unwrap();
    assert!(s.notifications[0].resolved);
}

fn invocation(n: u64, invocation: &str, state: AgentState) -> HookEvent {
    let mut e = event(n, state);
    e.agent_invocation_id = invocation.into();
    e
}

#[test]
fn newer_invocation_resolves_orphaned_notices() {
    for start in [AgentState::Running, AgentState::Unknown] {
        let mut s = setup();
        s.settings.dismissal = Dismissal::OnResolve;
        s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
        s.apply_hook(invocation(2, "b", start)).unwrap();
        let n = &s.notifications[0];
        assert!(n.resolved && n.dismissed, "{start:?}");
        // Lifecycle of the old record is not changed by notice resolution.
        assert_eq!(s.agents[0].state, AgentState::WaitingInput);
    }
}

#[test]
fn late_event_from_an_unseen_invocation_keeps_pending_notices() {
    let mut s = setup();
    s.settings.dismissal = Dismissal::OnResolve;
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    s.apply_hook(invocation(2, "old", AgentState::Completed))
        .unwrap();
    let waiting = s.notifications.iter().find(|n| n.invocation_id == "a");
    assert!(waiting.is_some_and(|n| !n.resolved && !n.dismissed));
}

#[test]
fn newer_invocation_in_another_session_keeps_notices() {
    let mut s = setup();
    let mut other = s.sessions[0].clone();
    other.id = "t".into();
    s.sessions.push(other);
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    let mut e = invocation(2, "b", AgentState::Running);
    e.terminal_session_id = "t".into();
    s.apply_hook(e).unwrap();
    assert!(!s.notifications[0].resolved);
}

#[test]
fn session_exit_resolves_open_notices() {
    let mut s = setup();
    s.settings.dismissal = Dismissal::OnResolve;
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    let revision = s.revision;
    s.resolve_session_notifications("s");
    assert!(s.notifications[0].resolved && s.notifications[0].dismissed);
    assert!(s.revision > revision);
    let revision = s.revision;
    s.resolve_session_notifications("s");
    assert_eq!(s.revision, revision, "nothing left to resolve");
}

#[test]
fn session_exit_under_manual_resolves_without_dismissing() {
    let mut s = setup();
    s.settings.dismissal = Dismissal::Manual;
    s.apply_hook(event(1, AgentState::WaitingInput)).unwrap();
    s.resolve_session_notifications("s");
    assert!(s.notifications[0].resolved && !s.notifications[0].dismissed);
}

#[test]
fn stale_events_and_other_invocations() {
    let mut s = setup();
    s.apply_hook(event(3, AgentState::Running)).unwrap();
    s.apply_hook(event(2, AgentState::WaitingPermission))
        .unwrap();
    assert!(s.notifications.is_empty());
    let mut e = event(4, AgentState::Completed);
    e.agent_invocation_id = "old-agent".into();
    s.apply_hook(e).unwrap();
    assert_eq!(s.agents[0].state, AgentState::Running);
}

#[test]
fn unsequenced_event_keeps_previous_sequence_for_stale_checks() {
    let mut s = setup();
    s.apply_hook(event(5, AgentState::Running)).unwrap();
    let mut unsequenced = event(6, AgentState::Completed);
    unsequenced.sequence = None;
    s.apply_hook(unsequenced).unwrap();
    assert_eq!(s.agents[0].sequence, Some(5));
    s.apply_hook(event(4, AgentState::Running)).unwrap();
    assert_eq!(s.agents[0].state, AgentState::Completed);
}

#[test]
fn oversized_hook_identity_fields_are_rejected() {
    let mut s = setup();
    let big = "x".repeat(100_000);
    let mut kind = event(1, AgentState::Running);
    kind.agent_kind.clone_from(&big);
    let mut request = event(2, AgentState::Running);
    request.request_id = Some(big.clone());
    let mut provider = event(3, AgentState::Running);
    provider.provider_session_id = Some(big.clone());
    let mut resume = event(4, AgentState::Running);
    resume.resume = Some(Resume {
        program: big,
        args: Vec::new(),
    });
    for e in [kind, request, provider, resume] {
        assert!(matches!(
            s.apply_hook(e),
            Err(StateError::HookTooLarge { .. })
        ));
    }
    assert!(s.agents.is_empty());
}

#[test]
fn recovery_does_not_relaunch() {
    let mut s = setup();
    s.recover();
    assert_eq!(s.sessions[0].lifecycle, Lifecycle::Interrupted);
    assert!(s.sessions[0].pid.is_none());
}

#[test]
fn recovery_preserves_history_loss_but_discards_previous_runtime_health() {
    let mut state = setup();
    state.sessions[0].truncated = true;
    state.degraded = Some("Output storage queue saturated; some history was not saved".into());
    state.daemon_executable = Some("/removed/daemon".into());
    state.attachment_helper_executable = Some("/removed/helper".into());
    state.attachment_helper_available = Some(false);
    state.recover();
    assert!(state.sessions[0].truncated);
    assert!(state.degraded.is_none());
    assert!(state.daemon_executable.is_none());
    assert!(state.attachment_helper_executable.is_none());
    assert!(state.attachment_helper_available.is_none());
}

#[test]
fn shell_quote_is_literal() {
    assert_eq!(quote("a'b$(x)"), "'a'\\''b$(x)'");
}

fn agent_for(session: &str, resume: bool) -> Agent {
    Agent {
        invocation_id: format!("agent-{session}"),
        session_id: session.into(),
        kind: "codex".into(),
        provider_session_id: resume.then(|| "provider-1".into()),
        state: AgentState::Stopped,
        sequence: None,
        updated: 0,
        resume: resume.then(|| Resume {
            program: "codex".into(),
            args: vec!["resume".into(), "provider-1".into()],
        }),
        process: None,
    }
}

#[test]
fn prune_keeps_only_live_or_resumable_ended_sessions() {
    let mut s = State::default();
    s.sessions
        .push(ended_session("plain-ended", Lifecycle::Ended));
    s.sessions
        .push(ended_session("plain-interrupted", Lifecycle::Interrupted));
    s.sessions
        .push(ended_session("resumable-ended", Lifecycle::Ended));
    s.sessions
        .push(ended_session("agent-without-resume", Lifecycle::Ended));
    let mut live = ended_session("live", Lifecycle::Running);
    live.lifecycle = Lifecycle::Running;
    s.sessions.push(live);
    s.agents.push(agent_for("resumable-ended", true));
    s.agents.push(agent_for("agent-without-resume", false));
    s.notifications.push(Notification {
        id: "n".into(),
        session_id: "plain-ended".into(),
        invocation_id: "x".into(),
        request_id: None,
        state: AgentState::Stopped,
        summary: String::new(),
        details: String::new(),
        created: 0,
        read: false,
        dismissed: false,
        resolved: false,
        snoozed_until: 0,
    });
    assert!(s.session_has_resume("resumable-ended"));
    assert!(!s.session_has_resume("plain-ended"));
    assert!(!s.session_has_resume("agent-without-resume"));
    let mut removed = s.prune_non_resumable_ended();
    removed.sort();
    assert_eq!(
        removed,
        vec![
            "agent-without-resume".to_string(),
            "plain-ended".to_string(),
            "plain-interrupted".to_string()
        ]
    );
    let kept: Vec<_> = s
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect();
    assert!(kept.contains(&"resumable-ended".to_string()));
    assert!(kept.contains(&"live".to_string()));
    assert!(s.notifications.is_empty());
    assert!(s.agents.iter().all(|a| a.session_id != "plain-ended"));
}

#[test]
fn compact_history_bounds_records_and_keeps_pending_attention() {
    fn notice(id: String, settled: bool) -> Notification {
        Notification {
            id,
            session_id: "s".into(),
            invocation_id: "x".into(),
            request_id: None,
            state: AgentState::Completed,
            summary: String::new(),
            details: String::new(),
            created: 0,
            read: settled,
            dismissed: settled,
            resolved: settled,
            snoozed_until: 0,
        }
    }
    let mut s = State::default();
    s.notifications.push(notice("pending".into(), false));
    for i in 0..(MAX_NOTIFICATIONS + 200) {
        s.notifications.push(notice(format!("n{i}"), true));
    }
    // Live and resumable agents must survive even when older than the cap.
    let mut running = agent_for("live-agent", false);
    running.state = AgentState::Running;
    s.agents.push(running);
    s.agents.push(agent_for("resumable-agent", true));
    for i in 0..(MAX_AGENTS + 200) {
        s.agents.push(agent_for(&format!("stopped-{i}"), false));
    }
    s.recent_events.push("event".into());
    s.compact_history();
    assert!(s.recent_events.is_empty());
    assert!(s.notifications.iter().any(|n| n.id == "pending"));
    assert!(s.notifications.len() <= MAX_NOTIFICATIONS + 1);
    assert!(s.agents.iter().any(|a| a.session_id == "live-agent"));
    assert!(s.agents.iter().any(|a| a.session_id == "resumable-agent"));
    assert!(s.agents.len() <= MAX_AGENTS + 2);
}

pub(crate) fn ended_session(id: &str, lifecycle: Lifecycle) -> Session {
    Session {
        remote: None,
        review: false,
        id: id.into(),
        project_id: "p".into(),
        label: id.into(),
        cwd: "/tmp".into(),
        kind: SessionKind::Shell,
        file: None,
        lifecycle,
        created: 0,
        exit_code: None,
        rows: 24,
        cols: 80,
        generation: "g".into(),
        pid: None,
        truncated: false,
        cwd_confirmed: true,
    }
}

#[cfg(unix)]
#[test]
fn atomic_replace_rewrites_symlink_target_and_keeps_mode() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("real.txt");
    let link = d.path().join("link.txt");
    fs::write(&target, "old").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    atomic_replace(&link, b"new").unwrap();
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2);
}

#[test]
fn a_live_daemon_drops_the_oldest_ended_agents_above_the_cap() {
    let mut state = setup();
    state.agents.push(agent_for("resumable-old", true));
    let mut live = agent_for("s", false);
    live.invocation_id = "live-old".into();
    state.agents.push(live);
    // Two above the cap once the new agent arrives.
    for i in 0..MAX_AGENTS.saturating_sub(1) {
        let mut ended = agent_for(&format!("ended-{i}"), false);
        ended.updated = u64::try_from(i).unwrap().saturating_add(1);
        state.agents.push(ended);
    }
    state.apply_hook(event(1, AgentState::Running)).unwrap();
    assert_eq!(state.agents.len(), MAX_AGENTS);
    assert!(state.agents.iter().any(|a| a.session_id == "resumable-old"));
    assert!(state.agents.iter().any(|a| a.invocation_id == "live-old"));
    assert!(state.agents.iter().any(|a| a.invocation_id == "a"));
    assert!(!state.agents.iter().any(|a| a.session_id == "ended-0"));
    assert!(!state.agents.iter().any(|a| a.session_id == "ended-1"));
    assert!(state.agents.iter().any(|a| a.session_id == "ended-2"));
}
