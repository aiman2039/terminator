use super::*;

#[test]
fn program_reports_group_by_terminal_and_program_and_clear_on_focus() {
    let (mut app, _ctx, _dir) = fixture();
    let (jobs, requests) = std::sync::mpsc::channel();
    app.jobs = jobs.into();
    app.state
        .capabilities
        .push(terminator_core::TERMINAL_NOTICES_CAPABILITY.into());
    app.state.sessions = vec![
        session_fixture("a", SessionKind::Shell),
        session_fixture("b", SessionKind::Shell),
    ];
    let report = |id: &str, session: &str, title: &str| TerminalNotice {
        id: id.into(),
        session_id: session.into(),
        title: title.into(),
        body: String::new(),
        created: 1,
        dismissed: false,
    };
    app.state.terminal_notices = vec![
        report("old", "a", "codex is waiting (permission)"),
        report("new", "a", "codex is done"),
        report("other", "b", "codex is done"),
        report("bell", "a", "Terminal"),
        report("claude", "a", "claude-code is done"),
    ];
    let index = app.sidebar_index();
    assert_eq!(
        index
            .terminal_pending
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        ["claude", "bell", "other", "new"]
    );
    app.active_session = Some("a".into());
    app.state.settings.dismissal = Dismissal::Manual;
    app.clear_focused_terminal_notices(|| true);
    app.state.settings.dismissal = Dismissal::OnFocus;
    app.clear_focused_terminal_notices(|| false);
    assert!(requests.try_recv().is_err());
    app.dismiss_terminal_reports("a", index.terminal_pending.last());
    assert_eq!(app.sidebar_index().terminal_pending.len(), 3);
    app.clear_focused_terminal_notices(|| true);
    app.clear_focused_terminal_notices(|| true);
    assert_eq!(app.sidebar_index().terminal_pending.len(), 2);
    let ids = requests
        .try_iter()
        .filter_map(|job| {
            if let Job::Control(request, _) = job
                && let Request::DismissTerminalNotice { id } = *request
            {
                Some(id)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(ids, ["old", "new", "claude"]);
}

#[test]
#[cfg(feature = "test-support")]
fn agents_inbox_lists_terminal_notices() {
    let (mut app, ctx, _dir) = fixture();
    app.state.sessions = vec![session_fixture("live-shell", SessionKind::Shell)];
    app.state.terminal_notices = vec![TerminalNotice {
        id: "tn".into(),
        session_id: "live-shell".into(),
        title: "Terminal".into(),
        body: "bell".into(),
        created: 1,
        dismissed: false,
    }];
    render_agents(&mut app, &ctx, vec![]);
    assert!(agent_target(&ctx, "terminal-row:live-shell").is_some());
    assert!(agent_target(&ctx, "terminal-go:live-shell").is_some());
    app.state.settings.dismissal = Dismissal::Manual;
    app.state
        .capabilities
        .push(terminator_core::TERMINAL_NOTICES_CAPABILITY.into());
    click_agent_target(&mut app, &ctx, "terminal-go:live-shell");
    assert_eq!(app.active_session.as_deref(), Some("live-shell"));
    assert!(app.state.terminal_notices[0].dismissed);
}
