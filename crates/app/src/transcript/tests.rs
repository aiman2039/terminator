//! Transcript window: the file comes only from the hook-reported id, the
//! read runs on the GUI services, and the window never writes to a PTY.
use super::view::empty_note;
use super::*;
#[cfg(unix)]
use crate::app::tests::support::painted_strings;
use crate::app::tests::support::{fixture, session_fixture};
#[cfg(unix)]
use eframe::egui;
use std::time::Duration;
use terminator_core::SessionKind;
#[cfg(unix)]
use terminator_core::agents::transcript::Tool;

fn agent(session: &str, kind: &str, id: Option<&str>) -> terminator_core::Agent {
    terminator_core::Agent {
        invocation_id: "i".into(),
        session_id: session.into(),
        kind: kind.into(),
        provider_session_id: id.map(str::to_owned),
        state: terminator_core::AgentState::Running,
        sequence: None,
        updated: 1,
        resume: None,
        process: None,
        parent_invocation_id: None,
        name: None,
    }
}

fn with_session(app: &mut App, agents: Vec<terminator_core::Agent>) {
    let mut state = app.state.clone();
    state.sessions = vec![session_fixture("s1", SessionKind::Shell)];
    state.agents = agents;
    state.revision = state.revision.saturating_add(1);
    app.apply_state(state);
}

#[cfg(unix)]
fn paint(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<String> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            events,
            ..Default::default()
        },
        |ui| app.transcript_dialog(&ui.ctx().clone()),
    );
    output.textures_delta.clear();
    painted_strings(&output.shapes)
}

#[test]
fn the_file_comes_only_from_the_hook_reported_plain_id() {
    let (mut app, _ctx, _dir) = fixture();
    assert_eq!(app.transcript_source("s1"), Ok(None), "no agent");
    with_session(&mut app, vec![agent("s1", "claude", None)]);
    assert_eq!(app.transcript_source("s1"), Ok(None), "no id yet");
    with_session(&mut app, vec![agent("s1", "claude", Some("../etc"))]);
    assert_eq!(app.transcript_source("s1"), Ok(None), "not a plain id");
    with_session(&mut app, vec![agent("s1", "codex", Some("01a2-b"))]);
    assert_eq!(
        app.transcript_source("s1"),
        Ok(Some((Agent::Codex, "01a2-b".into())))
    );
    with_session(&mut app, vec![agent("s1", "gemini", Some("g1"))]);
    assert_eq!(app.transcript_source("s1"), Err("Gemini CLI".into()));
    app.open_transcript("s1");
    assert!(matches!(app.transcript.status, Status::Unsupported(_)));
    assert!(app.transcript.tail.is_none(), "nothing is read");
}

#[test]
fn empty_states_name_why_nothing_shows() {
    assert!(
        empty_note(&Status::NoId, true)
            .unwrap()
            .contains("not reported")
    );
    assert!(
        empty_note(&Status::NotFound, true)
            .unwrap()
            .contains("No conversation file")
    );
    assert_eq!(empty_note(&Status::Reading, false), None);
}

#[test]
fn the_window_reads_the_file_on_the_gui_services_and_follows_it() {
    let (mut app, _ctx, dir) = fixture();
    with_session(&mut app, vec![agent("s1", "claude", Some("abc"))]);
    let path = dir.path().join("abc.jsonl");
    let line = |text: &str| {
        format!(
            "{}\n",
            serde_json::json!({"type":"user","message":{"content": text}})
        )
    };
    std::fs::write(&path, line("first")).unwrap();
    app.open_transcript("s1");
    app.transcript.path = Some(path.clone());
    let wait_for = |app: &mut App, count: usize| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            app.transcript.last_poll = None;
            app.transcript_tick();
            if app.transcript.turns.len() == count {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    };
    assert!(wait_for(&mut app, 1), "{:?}", app.transcript.status);
    assert_eq!(app.transcript.status, Status::Reading);
    std::fs::write(&path, format!("{}{}", line("first"), line("second"))).unwrap();
    assert!(wait_for(&mut app, 2));
    std::fs::write(&path, line("new")).unwrap();
    assert!(wait_for(&mut app, 1), "a shorter file starts over");
    assert_eq!(app.transcript.turns, vec![Turn::User("new".into())]);
}

/// A real PTY running `cat`; its line discipline echoes what is written.
#[cfg(unix)]
fn echo_backend(app: &mut App, ctx: &egui::Context, sid: &str) {
    let backend = egui_term::TerminalBackend::new(
        7,
        ctx.clone(),
        app.pty_tx.clone(),
        egui_term::BackendSettings {
            shell: "/bin/cat".into(),
            ..Default::default()
        },
    )
    .unwrap();
    app.backends.insert(sid.to_owned(), backend);
}

#[cfg(unix)]
#[test]
fn transcript_view_never_writes_to_pty() {
    let (mut app, ctx, _dir) = fixture();
    with_session(&mut app, vec![agent("s1", "claude", Some("abc"))]);
    echo_backend(&mut app, &ctx, "s1");
    app.open_transcript("s1");
    // No read job: the turns are set directly.
    app.transcript.tail = None;
    app.transcript.status = Status::Reading;
    app.transcript.turns = vec![
        Turn::User("fix it".into()),
        Turn::Assistant("Done **now**".into()),
        Turn::Tool(Tool {
            name: "Bash".into(),
            summary: "cargo test".into(),
            input_preview: "cargo test".into(),
            result_preview: Some("ok".into()),
            error: false,
        }),
    ];
    // A new window sizes itself on its first frame and paints on the next.
    paint(&mut app, &ctx, Vec::new());
    let shown = paint(&mut app, &ctx, Vec::new());
    for text in ["You", "fix it", "Done ", "now", "Reply…"] {
        assert!(shown.iter().any(|s| s.contains(text)), "{text}: {shown:?}");
    }
    let typing = vec![
        egui::Event::Text("leaked".into()),
        egui::Event::Paste("pasted".into()),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    for _ in 0..3 {
        paint(&mut app, &ctx, typing.clone());
    }
    // Reply… opens the composer at most; it never types.
    app.transcript_reply();
    assert!(
        app.composer
            .open
            .as_ref()
            .is_none_or(|open| open.text.is_empty())
    );
    std::thread::sleep(Duration::from_millis(300));
    let backend = app.backends.get_mut("s1").unwrap();
    backend.sync();
    backend.select_all();
    let screen = backend.selectable_content();
    assert!(
        !screen.contains("leaked") && !screen.contains("pasted") && !screen.contains("fix it"),
        "{screen:?}"
    );
    assert!(app.transcript.open, "typing does not close the window");
}
