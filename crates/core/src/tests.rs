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
fn random_tokens_are_256_bits_and_constant_time_compare_works() {
    let first = random_token();
    let again = random_token();
    assert_eq!(first.len(), 43, "32 bytes base64url without padding");
    assert_ne!(first, again);
    assert!(
        first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert!(constant_time_eq(&first, &first));
    let mut changed = first.clone().into_bytes();
    changed[0] ^= 1;
    let changed = String::from_utf8(changed).unwrap();
    assert!(!constant_time_eq(&first, &changed));
    assert!(!constant_time_eq(&first, first.get(..42).unwrap()));
    assert!(!constant_time_eq("", "x"));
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
    assert_eq!(state.agents.len(), 0);
    assert_eq!(state.notifications.len(), 0);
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
    assert_eq!(state.agents.len(), 0);
    assert_eq!(state.notifications.len(), 0);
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
    assert_eq!(s.notifications.len(), 0);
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
    assert_eq!(s.agents.len(), 0);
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
        parent_invocation_id: None,
        name: None,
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
        prompt_key: None,
        turn_id: None,
        passive: false,
        uncertain: false,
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
    assert_eq!(s.notifications.len(), 0);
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
            prompt_key: None,
            turn_id: None,
            passive: false,
            uncertain: false,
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
    assert_eq!(s.recent_events.len(), 0);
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

fn permission_request(seq: u64, request_id: Option<&str>, key: &str, summary: &str) -> HookEvent {
    let mut e = event(seq, AgentState::WaitingPermission);
    e.event_id = format!("perm-{seq}");
    e.request_id = request_id.map(str::to_owned);
    e.summary = summary.into();
    e.prompt = Some(crate::remote_relay::PromptSignal::Open {
        key: key.into(),
        tool: "Bash".into(),
        summary: summary.into(),
        truncated: Some(false),
        complete: true,
        details: Vec::new(),
    });
    e
}

#[test]
fn late_permission_reminder_after_stop_never_reopens_the_turn() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let mut stop = event(1, AgentState::Completed);
    stop.request_id = None;
    state.apply_hook(stop).unwrap();
    let before = state.agents[0].state;
    let notices = format!("{:?}", state.notifications);
    let revision = state.revision;
    let mut reminder = event(2, AgentState::WaitingPermission);
    reminder.request_id = None;
    reminder.prompt = Some(PromptSignal::Reminder);
    assert!(state.apply_hook(reminder).unwrap().is_none());
    assert_eq!(state.agents[0].state, before);
    assert_eq!(format!("{:?}", state.notifications), notices);
    assert_eq!(state.revision, revision, "ignored reminder changes nothing");
}

#[test]
fn permission_reminder_with_open_request_is_ignored() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let open = permission_request(1, Some("r1"), "k1", "cargo test");
    assert!(state.apply_hook(open).unwrap().is_some());
    let notices = state.notifications.len();
    let revision = state.revision;
    let mut reminder = event(2, AgentState::WaitingPermission);
    reminder.request_id = None;
    reminder.prompt = Some(PromptSignal::Reminder);
    assert!(state.apply_hook(reminder).unwrap().is_none());
    assert_eq!(state.notifications.len(), notices);
    assert_eq!(state.revision, revision);
}

#[test]
fn exact_duplicate_permission_delivery_changes_nothing() {
    let mut state = setup();
    assert!(
        state
            .apply_hook(permission_request(1, Some("r1"), "k1", "cargo test"))
            .unwrap()
            .is_some()
    );
    let revision = state.revision;
    assert!(
        state
            .apply_hook(permission_request(2, Some("r1"), "k1", "cargo test"))
            .unwrap()
            .is_none()
    );
    assert_eq!(state.revision, revision);
    assert_eq!(state.notifications.len(), 1);
}

#[test]
fn conflicting_request_id_body_marks_existing_notice_uncertain() {
    let mut state = setup();
    state
        .apply_hook(permission_request(1, Some("r1"), "k1", "cargo test"))
        .unwrap();
    let nid = state
        .apply_hook(permission_request(2, Some("r1"), "k2", "rm -rf x"))
        .unwrap();
    assert!(nid.is_none(), "conflict adds no second alert");
    assert_eq!(state.notifications.len(), 1);
    assert!(state.notifications[0].uncertain);
}

#[test]
fn other_tool_finish_keeps_another_permission_notice_until_it_closes() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let open = permission_request(1, None, "k1", "tool A");
    state.apply_hook(open).unwrap();
    let mut other = event(2, AgentState::Running);
    other.event_id = "b".into();
    other.request_id = None;
    other.summary = "tool B finished".into();
    other.prompt = Some(PromptSignal::Close { key: "k2".into() });
    state.apply_hook(other).unwrap();
    assert!(!state.notifications[0].resolved, "A remains visible");
    let mut close = event(3, AgentState::Running);
    close.event_id = "a-done".into();
    close.request_id = None;
    close.prompt = Some(PromptSignal::Close { key: "k1".into() });
    state.apply_hook(close).unwrap();
    assert!(state.notifications[0].resolved);
}

#[test]
fn identical_permission_calls_stay_separate_and_close_one_by_one() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    state
        .apply_hook(permission_request(1, None, "k1", "cargo test"))
        .unwrap();
    state
        .apply_hook(permission_request(2, None, "k1", "cargo test"))
        .unwrap();
    assert_eq!(state.notifications.len(), 2);
    let mut close = event(3, AgentState::Running);
    close.event_id = "close".into();
    close.request_id = None;
    close.prompt = Some(PromptSignal::Close { key: "k1".into() });
    state.apply_hook(close).unwrap();
    let open = state.notifications.iter().filter(|n| !n.resolved).count();
    assert_eq!(open, 1, "one call closed, the other stays");
}

#[test]
fn idle_reminder_retains_completed_and_never_replaces_a_pending_question() {
    let mut state = setup();
    let question = event(1, AgentState::WaitingInput);
    state.apply_hook(question).unwrap();
    let mut idle = event(2, AgentState::Completed);
    idle.idle_reminder = true;
    assert!(state.apply_hook(idle).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::WaitingInput);

    let mut state = setup();
    let mut stop = event(1, AgentState::Completed);
    stop.request_id = None;
    state.apply_hook(stop).unwrap();
    let mut idle = event(2, AgentState::Completed);
    idle.idle_reminder = true;
    let notices = state.notifications.len();
    assert!(state.apply_hook(idle).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::Completed);
    assert_eq!(state.notifications.len(), notices);
}

#[test]
fn child_completion_never_drives_the_parent_session_and_closes_its_own_request() {
    let mut state = setup();
    let parent = event(1, AgentState::Running);
    state.apply_hook(parent).unwrap();
    let root = state.agents[0].invocation_id.clone();
    let mut child = permission_request(1, None, "kc", "child tool");
    child.agent_invocation_id = format!("{root}:sub:child-1");
    child.parent_invocation_id = Some(root.clone());
    child.subagent_name = Some("Explore".into());
    state.apply_hook(child).unwrap();
    let mut other = permission_request(1, None, "kd", "other child tool");
    other.event_id = "child2-open".into();
    other.agent_invocation_id = format!("{root}:sub:child-2");
    other.parent_invocation_id = Some(root.clone());
    other.subagent_name = Some("Plan".into());
    state.apply_hook(other).unwrap();
    assert_eq!(
        state.notifications.iter().filter(|n| !n.resolved).count(),
        2
    );
    let mut child_stop = event(2, AgentState::Completed);
    child_stop.event_id = "child-stop".into();
    child_stop.request_id = None;
    child_stop.agent_invocation_id = format!("{root}:sub:child-1");
    child_stop.parent_invocation_id = Some(root.clone());
    state.apply_hook(child_stop).unwrap();
    let root_agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == root)
        .unwrap();
    assert_eq!(root_agent.state, AgentState::Running);
    let selected = crate::agents::select_matched_agent(state.agents.iter()).unwrap();
    assert_eq!(selected.invocation_id, root);
    assert!(
        state
            .notifications
            .iter()
            .any(|n| n.invocation_id == format!("{root}:sub:child-2") && !n.resolved)
    );
}

#[test]
fn permission_reminder_never_replaces_a_pending_question() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let question = event(1, AgentState::WaitingInput);
    state.apply_hook(question).unwrap();
    let mut reminder = event(2, AgentState::WaitingPermission);
    reminder.request_id = None;
    reminder.prompt = Some(PromptSignal::Reminder);
    assert!(state.apply_hook(reminder).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::WaitingInput);
    assert_eq!(state.notifications.len(), 1);
}

#[test]
fn unrelated_close_resolves_passive_permission_and_input_notices() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let mut passive = event(1, AgentState::WaitingPermission);
    passive.request_id = None;
    passive.prompt = Some(PromptSignal::Reminder);
    state.apply_hook(passive).unwrap();
    assert_eq!(state.notifications.len(), 1);
    let mut close = event(2, AgentState::Running);
    close.request_id = None;
    close.prompt = Some(PromptSignal::Close {
        key: "other".into(),
    });
    state.apply_hook(close).unwrap();
    assert!(state.notifications[0].resolved);

    let mut state = setup();
    state
        .apply_hook(event(1, AgentState::WaitingInput))
        .unwrap();
    let mut close = event(2, AgentState::Running);
    close.request_id = None;
    close.prompt = Some(PromptSignal::Close {
        key: "other".into(),
    });
    state.apply_hook(close).unwrap();
    assert!(
        !state.notifications[0].resolved,
        "a question waits for its reply"
    );
}

#[test]
fn child_completion_raises_no_completion_notice_while_parent_continues() {
    let mut state = setup();
    let mut parent = event(1, AgentState::Running);
    parent.request_id = None;
    state.apply_hook(parent).unwrap();
    let root = state.agents[0].invocation_id.clone();
    let mut child = event(1, AgentState::Completed);
    child.event_id = "child-done".into();
    child.request_id = None;
    child.agent_invocation_id = format!("{root}:sub:c1");
    child.parent_invocation_id = Some(root.clone());
    child.subagent_name = Some("Explore".into());
    assert!(state.apply_hook(child).unwrap().is_none());
    assert!(
        state
            .notifications
            .iter()
            .all(|n| n.invocation_id == root || n.state != AgentState::Completed)
    );
    let root_agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == root)
        .unwrap();
    assert_eq!(root_agent.state, AgentState::Running);
}

#[test]
fn a_stale_idle_completion_never_erases_failure_or_its_notice() {
    let mut state = setup();
    let mut error = event(1, AgentState::Failed);
    error.request_id = None;
    error.details = "session.error".into();
    state.apply_hook(error).unwrap();
    assert_eq!(state.agents[0].state, AgentState::Failed);
    assert_eq!(state.notifications.len(), 1);
    let mut idle = event(2, AgentState::Completed);
    idle.request_id = None;
    idle.details = "session.idle".into();
    idle.prompt = None;
    assert!(state.apply_hook(idle).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::Failed);
    assert!(!state.notifications[0].resolved);
}

#[test]
fn duplicate_permission_after_stop_never_reopens_the_wait() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    state
        .apply_hook(permission_request(1, Some("r1"), "k1", "cargo test"))
        .unwrap();
    let mut stop = event(2, AgentState::Completed);
    stop.request_id = None;
    stop.prompt = Some(PromptSignal::ClearAll);
    state.apply_hook(stop).unwrap();
    assert_eq!(state.agents[0].state, AgentState::Completed);
    let notices = state.notifications.len();
    let duplicate = permission_request(3, Some("r1"), "k1", "cargo test");
    assert!(state.apply_hook(duplicate).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::Completed);
    assert_eq!(state.notifications.len(), notices);
    assert!(
        state
            .notifications
            .iter()
            .all(|n| n.resolved || n.state != AgentState::WaitingPermission)
    );
}

#[test]
fn idle_reminder_never_replaces_an_open_permission_or_unknown_turn() {
    let mut state = setup();
    state
        .apply_hook(permission_request(1, None, "k1", "cargo test"))
        .unwrap();
    let mut other = event(2, AgentState::Running);
    other.event_id = "other-running".into();
    other.request_id = None;
    state.apply_hook(other).unwrap();
    let mut idle = event(3, AgentState::Completed);
    idle.request_id = None;
    idle.idle_reminder = true;
    assert!(state.apply_hook(idle).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::Running);
    assert!(!state.notifications[0].resolved);

    let mut state = setup();
    let mut interrupt = event(1, AgentState::Unknown);
    interrupt.request_id = None;
    interrupt.prompt = Some(crate::remote_relay::PromptSignal::ClearAll);
    state.apply_hook(interrupt).unwrap();
    let mut reminder = event(2, AgentState::WaitingPermission);
    reminder.request_id = None;
    reminder.prompt = Some(crate::remote_relay::PromptSignal::Reminder);
    assert!(state.apply_hook(reminder).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::Unknown);
}

#[test]
fn root_stop_clears_child_requests_and_quiet_completion() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let mut parent = event(1, AgentState::Running);
    parent.request_id = None;
    state.apply_hook(parent).unwrap();
    let root = state.agents[0].invocation_id.clone();
    let mut child = permission_request(1, None, "kc", "child tool");
    child.event_id = "child-open".into();
    child.agent_invocation_id = format!("{root}:sub:c1");
    child.parent_invocation_id = Some(root.clone());
    child.subagent_name = Some("Explore".into());
    state.apply_hook(child).unwrap();
    assert_eq!(state.notifications.len(), 1);
    let mut stop = event(2, AgentState::Completed);
    stop.event_id = "root-stop".into();
    stop.request_id = None;
    stop.prompt = Some(PromptSignal::ClearAll);
    assert!(
        state.apply_hook(stop).unwrap().is_none(),
        "completion is quiet"
    );
    assert!(state.notifications[0].resolved);
    assert_eq!(state.agents[0].state, AgentState::Completed);
}

#[test]
fn unrelated_running_keeps_a_pending_question_until_its_reply_or_close() {
    use crate::remote_relay::PromptSignal;
    let mut state = setup();
    let mut question = event(1, AgentState::WaitingInput);
    question.request_id = Some("tool-ask".into());
    state.apply_hook(question).unwrap();
    let mut other = event(2, AgentState::Running);
    other.event_id = "other-tool".into();
    other.request_id = Some("tool-other".into());
    other.prompt = Some(PromptSignal::Close {
        key: "other".into(),
    });
    state.apply_hook(other).unwrap();
    assert!(!state.notifications[0].resolved);
    let mut answered = event(3, AgentState::Running);
    answered.event_id = "question-replied".into();
    answered.request_id = Some("tool-ask".into());
    answered.question_resolved = true;
    state.apply_hook(answered).unwrap();
    assert!(state.notifications[0].resolved);
}

#[test]
fn open_without_request_id_after_stop_cannot_reopen_the_wait() {
    let mut state = setup();
    let stop = event(1, AgentState::Completed);
    state.apply_hook(stop).unwrap();
    let stale = permission_request(2, None, "k1", "cargo test");
    assert!(state.apply_hook(stale).unwrap().is_none());
    assert_eq!(state.agents[0].state, AgentState::Completed);
    assert!(
        state
            .notifications
            .iter()
            .all(|n| n.state != AgentState::WaitingPermission)
    );
}

#[test]
fn root_idle_reminder_respects_a_waiting_child_request() {
    let mut state = setup();
    let mut parent = event(1, AgentState::Running);
    parent.request_id = None;
    state.apply_hook(parent).unwrap();
    let root = state.agents[0].invocation_id.clone();
    let mut child = permission_request(1, None, "kc", "child tool");
    child.event_id = "child-open".into();
    child.agent_invocation_id = format!("{root}:sub:c1");
    child.parent_invocation_id = Some(root.clone());
    child.subagent_name = Some("Explore".into());
    state.apply_hook(child).unwrap();
    let mut idle = event(2, AgentState::Completed);
    idle.event_id = "idle".into();
    idle.request_id = None;
    idle.idle_reminder = true;
    assert!(state.apply_hook(idle).unwrap().is_none());
    let parent_agent = state
        .agents
        .iter()
        .find(|a| a.invocation_id == root)
        .unwrap();
    assert_eq!(parent_agent.state, AgentState::Running);
    assert!(
        state
            .notifications
            .iter()
            .any(|n| n.invocation_id.contains(":sub:") && !n.resolved)
    );
}

#[test]
fn passive_notification_wait_closes_on_a_later_running_event() {
    let mut state = setup();
    let mut dialog = event(1, AgentState::WaitingInput);
    dialog.request_id = None;
    dialog.notification_only = true;
    state.apply_hook(dialog).unwrap();
    assert!(state.notifications[0].passive);
    let mut running = event(2, AgentState::Running);
    running.event_id = "running".into();
    running.request_id = None;
    state.apply_hook(running).unwrap();
    assert!(state.notifications[0].resolved);
}
