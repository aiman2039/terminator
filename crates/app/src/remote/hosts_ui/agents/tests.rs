use super::*;
use crate::app::tests::support::{fixture, session_fixture};
use terminator_core::{
    SessionKind,
    remote::{self, RemoteSession},
};

/// The New swarm form offers a host with the number of its agents that
/// match the worker role.
fn assert_swarm_hosts(app: &mut App, ctx: &egui::Context) {
    let mut second = app.state.sessions.last().unwrap().clone();
    second.id = "second".into();
    app.state.sessions.push(second);
    let sessions = &mut app.remote_ui.hosts.agents.sessions;
    let mut report = sessions["worker"].report.clone().unwrap();
    report.session = "second".into();
    sessions.insert(
        "second".into(),
        Monitor {
            received: Some(Instant::now()),
            checked: Some(Instant::now()),
            report: Some(report),
            ..Default::default()
        },
    );
    let none = Default::default();
    let hosts = app.worker_hosts("codex", &none).unwrap();
    assert_eq!((hosts.len(), hosts[0].targets.len()), (1, 2));
    assert_eq!(hosts[0].status, "Mosh · Ready");
    for (command, status) in [
        ("claude", "Needs claude"),
        ("codex --model x", "Needs codex · x"),
        ("make work", "Needs a plain codex or claude worker"),
    ] {
        let hosts = app.worker_hosts(command, &none).unwrap();
        assert_eq!(hosts[0].targets.len(), 0);
        assert_eq!(hosts[0].status, status);
    }
    app.swarm.new_form.open = true;
    app.swarm.new_form.worker = "codex".into();
    app.swarm.new_form.remote = [("remote".to_owned(), 2)].into();
    for page in [App::swarm_board_view, App::ssh_page_center] {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| page(app, ui));
        output.textures_delta.clear();
    }
    app.swarm.new_form.open = false;
    app.state.sessions.pop();
    app.remote_ui.hosts.agents.sessions.remove("second");
}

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
        transport: Default::default(),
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
        model: None,
        folder: "/work".into(),
        head: "commit".into(),
        current_head: "commit".into(),
        dirty: None,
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
    assert_eq!(app.verified_machines().len(), 0);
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
    assert_swarm_hosts(&mut app, &ctx);
    let monitor = app
        .remote_ui
        .hosts
        .agents
        .sessions
        .get_mut("worker")
        .unwrap();
    assert!(monitor.pending.is_none());
    monitor.error = Some("offline".into());
    assert_eq!(app.verified_machines().len(), 0);
    let monitor = app
        .remote_ui
        .hosts
        .agents
        .sessions
        .get_mut("worker")
        .unwrap();
    monitor.error = None;
    monitor.report.as_mut().unwrap().reply = "PONG different".into();
    assert_eq!(app.verified_machines().len(), 0);
}
