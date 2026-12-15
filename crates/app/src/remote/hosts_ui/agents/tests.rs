use super::*;
use crate::app::tests::support::{fixture, session_fixture};
use terminator_core::{
    SessionKind,
    remote::{self, RemoteSession},
};

#[test]
fn setup_and_inbox_reuse_only_current_verified_mosh_sessions() {
    let (mut app, ctx, _dir) = fixture();
    app.connected = true;
    let host: RemoteProject = serde_json::from_value(serde_json::json!({
        "id":"remote","name":"Host","ssh":{"host":"fixture"},"root":"/srv"
    }))
    .unwrap();
    let mut session = session_fixture("worker", SessionKind::Shell);
    session.project_id = host.id.clone();
    session.remote = Some(RemoteSession {
        agent: true,
        ssh: host.ssh.clone(),
        root: host.root.clone(),
        cwd: host.root.clone(),
        editor_socket: None,
    });
    app.state.remote_projects.push(host);
    app.state.sessions.push(session);
    let report = Report {
        session: "worker".into(),
        phase: Phase::Ready,
        provider: Some(Provider::Codex),
        folder: "/work".into(),
        head: "commit".into(),
        current_head: "commit".into(),
        thread: "thread".into(),
        challenge: "abc".into(),
        reply: "PONG abc".into(),
        turn: String::new(),
        result: String::new(),
        error: String::new(),
    };
    app.remote_ui.hosts.agents.sessions.insert(
        "worker".into(),
        Monitor {
            received: Some(Instant::now()),
            checked: Some(Instant::now()),
            report: Some(report),
            ..Default::default()
        },
    );
    assert!(app.verified_machines().is_empty());
    app.state
        .capabilities
        .extend([remote::CAPABILITY.into(), agent::CAPABILITY.into()]);
    app.open_agent_setup();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.ssh_page_center(ui);
        assert!(app.remote_agent_links(ui, None));
    });
    output.textures_delta.clear();
    assert_eq!(app.verified_machines().len(), 1);
    let monitor = app
        .remote_ui
        .hosts
        .agents
        .sessions
        .get_mut("worker")
        .unwrap();
    assert!(monitor.pending.is_none());
    monitor.error = Some("offline".into());
    assert!(app.verified_machines().is_empty());
    let monitor = app
        .remote_ui
        .hosts
        .agents
        .sessions
        .get_mut("worker")
        .unwrap();
    monitor.error = None;
    monitor.report.as_mut().unwrap().reply = "PONG different".into();
    assert!(app.verified_machines().is_empty());
}
