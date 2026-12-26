//! Drafts and the inbox Reply, with real PTYs that run `cat`: each echoes
//! what is written to it.
use super::view::ComposerAct;
use super::*;
use crate::app::tests::support::{
    NoticeFixtureInput, fixture, key_press, notice_fixture, painted_strings, session_fixture,
};
use crate::sidebar_ui::AttentionAction;
use eframe::egui;
use std::time::Duration;
use terminator_core::agents::{DetectedAgent, PresenceOutcome, ProcessIdentity, TerminalPresence};
use terminator_core::{AGENT_PRESENCE_CAPABILITY, Agent, SessionKind, now};

fn echo_backend(app: &mut App, ctx: &egui::Context, sid: &str) {
    let id = if sid == "one" { 7 } else { 8 };
    let settings = egui_term::BackendSettings {
        shell: "/bin/cat".into(),
        ..Default::default()
    };
    let backend = egui_term::TerminalBackend::new(id, ctx.clone(), app.pty_tx.clone(), settings);
    assert!(backend.is_ok(), "no PTY for {sid}");
    app.backends
        .extend(backend.ok().map(|backend| (sid.to_owned(), backend)));
}

/// Two live Claude Code terminals, `one` and `two`, that wait for input.
fn agents() -> (App, egui::Context, tempfile::TempDir) {
    let (mut app, ctx, dir) = fixture();
    app.state
        .capabilities
        .push(AGENT_PRESENCE_CAPABILITY.into());
    for sid in ["one", "two"] {
        app.state
            .sessions
            .push(session_fixture(sid, SessionKind::Shell));
        app.state.presence.push(TerminalPresence {
            session_id: sid.into(),
            generation: "fixture".into(),
            agents: vec![DetectedAgent {
                kind: "claude".into(),
                process: ProcessIdentity {
                    pid: 200,
                    start_time: 500,
                },
                foreground: true,
            }],
            outcome: PresenceOutcome::Verified,
            observed_at: now(),
        });
        app.state.agents.push(Agent {
            invocation_id: sid.into(),
            session_id: sid.into(),
            kind: "claude".into(),
            provider_session_id: None,
            state: AgentState::WaitingInput,
            sequence: None,
            updated: now(),
            resume: None,
            process: None,
            parent_invocation_id: None,
            name: None,
        });
        echo_backend(&mut app, &ctx, sid);
    }
    app.reconcile_presentations();
    assert_eq!(app.ask_targets().len(), 2, "both agents take prompts");
    (app, ctx, dir)
}

/// One frame of the composer window; returns the painted text.
fn paint(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<String> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1000.0, 800.0),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.composer_dialog(&ui.ctx().clone()));
    output.textures_delta.clear();
    painted_strings(&output.shapes)
}

/// Opens the composer for `sid` and types `text` into it.
fn write(app: &mut App, ctx: &egui::Context, sid: &str, text: &str) {
    app.open_composer_for(sid.into());
    paint(app, ctx, Vec::new());
    paint(app, ctx, Vec::new());
    paint(app, ctx, vec![egui::Event::Text(text.into())]);
}

fn open_text(app: &App) -> Option<&str> {
    app.composer.open.as_ref().map(|open| open.text.as_str())
}

/// Runs `act` on the open composer as the window does.
fn act(app: &mut App, ctx: &egui::Context, act: ComposerAct) -> bool {
    assert!(app.composer.open.is_some(), "the composer is open");
    let mut open = app.composer.open.take().unwrap_or_default();
    let keep = app.apply_composer_act(ctx, &mut open, act);
    if keep {
        app.composer.open = Some(open);
    }
    keep
}

/// Waits until the terminal shows `text`.
fn shows(app: &mut App, sid: &str, text: &str) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        let Some(backend) = app.backends.get_mut(sid) else {
            return false;
        };
        backend.sync();
        backend.select_all();
        if backend.selectable_content().contains(text) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn escape_keeps_one_draft_per_session_and_opening_restores_it() {
    let (mut app, ctx, _dir) = agents();
    write(&mut app, &ctx, "one", "draft one");
    paint(&mut app, &ctx, vec![key_press(egui::Key::Escape)]);
    assert!(app.composer.open.is_none(), "Esc closes the window");
    write(&mut app, &ctx, "two", "draft two");
    // A switch to another agent keeps the open draft too.
    app.open_composer_for("one".into());
    assert_eq!(open_text(&app), Some("draft one"));
    assert_eq!(app.composer.drafts["two"], "draft two");
    // The caret is after the restored text.
    paint(&mut app, &ctx, Vec::new());
    paint(&mut app, &ctx, vec![egui::Event::Text("!".into())]);
    assert_eq!(open_text(&app), Some("draft one!"));
}

#[test]
fn a_pasted_or_queued_prompt_leaves_no_draft() {
    let (mut app, ctx, _dir) = agents();
    write(&mut app, &ctx, "one", "pasted words");
    assert!(!act(&mut app, &ctx, ComposerAct::Paste));
    assert!(shows(&mut app, "one", "pasted words"));
    app.open_composer_for("one".into());
    assert_eq!(open_text(&app), Some(""));
    write(&mut app, &ctx, "one", "queued words");
    assert!(act(&mut app, &ctx, ComposerAct::Queue));
    assert_eq!(open_text(&app), Some(""));
    paint(&mut app, &ctx, vec![key_press(egui::Key::Escape)]);
    assert_eq!(app.composer.drafts.len(), 0);
    // A full queue refuses the prompt and keeps the text.
    while app.queue_prompt("one", "more") {}
    write(&mut app, &ctx, "one", "one too many");
    assert!(act(&mut app, &ctx, ComposerAct::Queue));
    assert_eq!(open_text(&app), Some("one too many"));
}

#[test]
fn an_ended_agent_keeps_the_window_and_takes_nothing() {
    let (mut app, ctx, _dir) = agents();
    write(&mut app, &ctx, "one", "keep me");
    app.state.presence[0].agents.clear();
    app.reconcile_presentations();
    let send = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    paint(&mut app, &ctx, vec![send]);
    let shown = paint(&mut app, &ctx, Vec::new());
    for text in [
        "To one · Ended",
        "The agent is no longer running. Your draft is kept.",
        "Copy",
    ] {
        assert!(shown.iter().any(|s| s == text), "{text}: {shown:?}");
    }
    assert_eq!(open_text(&app), Some("keep me"));
    assert!(act(&mut app, &ctx, ComposerAct::Copy));
    assert_eq!(app.info.as_deref(), Some("Draft copied"));
    std::thread::sleep(Duration::from_millis(200));
    let backend = app.backends.get_mut("one").unwrap();
    backend.sync();
    backend.select_all();
    assert!(!backend.selectable_content().contains("keep me"));
    // With nothing to keep, the window closes as before.
    app.composer.open.as_mut().unwrap().text.clear();
    paint(&mut app, &ctx, Vec::new());
    assert!(app.composer.open.is_none());
}

#[test]
fn a_removed_session_drops_its_draft() {
    let (mut app, ctx, _dir) = agents();
    write(&mut app, &ctx, "one", "gone soon");
    paint(&mut app, &ctx, vec![key_press(egui::Key::Escape)]);
    let mut state = app.state.clone();
    state.revision = state.revision.saturating_add(1);
    app.apply_state(state.clone());
    assert_eq!(app.composer.drafts.len(), 1);
    state.sessions.retain(|s| s.id != "one");
    state.revision = state.revision.saturating_add(1);
    app.apply_state(state);
    assert_eq!(app.composer.drafts.len(), 0);
}

fn waiting_notice(app: &mut App, sid: &str, state: AgentState) {
    let notice = notice_fixture(NoticeFixtureInput {
        id: "wait",
        session: sid,
        state,
        created: now(),
    });
    app.state.notifications = vec![notice];
}

#[test]
fn an_inbox_reply_sends_and_stays_in_the_present_tab() {
    let (mut app, ctx, _dir) = agents();
    app.active_session = Some("one".into());
    waiting_notice(&mut app, "two", AgentState::WaitingInput);
    app.apply_notice_action("wait".into(), AttentionAction::Reply);
    paint(&mut app, &ctx, Vec::new());
    assert_eq!(app.composer.open.as_ref().unwrap().target, "two");
    paint(
        &mut app,
        &ctx,
        vec![egui::Event::Text("reply words".into())],
    );
    assert!(!act(&mut app, &ctx, ComposerAct::PasteSend));
    assert!(shows(&mut app, "two", "reply words"));
    assert_eq!(app.active_session.as_deref(), Some("one"));
    assert!(app.composer_holds("two"), "the hidden terminal stays");
    // The other ways to open the composer still show the agent.
    write(&mut app, &ctx, "two", "more words");
    assert!(!act(&mut app, &ctx, ComposerAct::Paste));
    assert_eq!(app.active_session.as_deref(), Some("two"));
}

#[test]
fn an_inbox_reply_never_types_into_a_permission_prompt() {
    let (mut app, ctx, _dir) = agents();
    waiting_notice(&mut app, "two", AgentState::WaitingInput);
    app.apply_notice_action("wait".into(), AttentionAction::Reply);
    paint(&mut app, &ctx, Vec::new());
    // The agent asks for a permission while the reply is written.
    app.state.agents[1].state = AgentState::WaitingPermission;
    app.reconcile_presentations();
    let open = app.composer.open.clone().unwrap();
    assert!(app.composer_block(&open).is_some());
    // And a Reply for a permission prompt opens nothing.
    app.composer.open = None;
    app.apply_notice_action("wait".into(), AttentionAction::Reply);
    paint(&mut app, &ctx, Vec::new());
    assert!(app.composer.open.is_none());
    assert!(app.info.as_deref().unwrap().contains("permission"));
}

#[cfg(feature = "test-support")]
#[test]
fn only_a_card_that_waits_for_input_offers_reply() {
    use crate::app::tests::support::{agent_target, render_agents};
    for (state, offered) in [
        (AgentState::WaitingInput, true),
        (AgentState::WaitingPermission, false),
        (AgentState::Completed, false),
    ] {
        let (mut app, ctx, _dir) = agents();
        crate::appearance::install(&ctx);
        waiting_notice(&mut app, "two", state);
        render_agents(&mut app, &ctx, Vec::new());
        render_agents(&mut app, &ctx, Vec::new());
        let reply = agent_target(&ctx, "agent-reply:two");
        assert_eq!(reply.is_some(), offered, "{state:?}");
        let go = agent_target(&ctx, "agent-go:two").unwrap();
        if let Some(reply) = reply {
            assert!(reply.right() <= go.left(), "Reply is the first button");
        }
        // Tab to the card, then R.
        let mut tab = 0;
        while app.composer.reply.is_none() && tab < 12 {
            render_agents(&mut app, &ctx, vec![key_press(egui::Key::Tab)]);
            render_agents(&mut app, &ctx, vec![key_press(egui::Key::R)]);
            tab += 1;
        }
        let want = offered.then_some("two");
        assert_eq!(app.composer.reply.as_deref(), want, "{state:?}");
    }
}
