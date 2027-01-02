//! Phone agent chat: only the hook-reported conversation, read only while
//! open, from fixture folders (never the user's own).
use super::terminal::{Rig, events, response, rig};
use crate::server::relock;
use std::time::{Duration, Instant};
use terminator_core::agents::conversations::Roots;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonEvent, PhoneOp};
use terminator_relay_proto::chat::Role;
use terminator_relay_proto::term::{Mode, error_code as term_code};

const CODEX: &str = include_str!("../../../../core/tests/fixtures/transcript/codex.jsonl");
pub(super) const ID: &str = "0199abcd-1234-7000-8000-00000000chat";

/// Points the chat reader at a fixture Codex folder with one rollout.
pub(super) fn codex_fixture(r: &Rig) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let day = dir.path().join("2026/12/16");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(
        day.join(format!("rollout-2026-12-16T10-00-00-{ID}.jsonl")),
        CODEX,
    )
    .unwrap();
    relock(&r.f.shared.remote_relay.hub)
        .chats()
        .set_roots(Roots {
            codex_sessions: Some(dir.path().to_path_buf()),
            ..Roots::default()
        });
    dir
}

pub(super) fn open_chat(r: &mut Rig) -> Vec<super::terminal::Msg> {
    let (auth, open_ctr) = r.auth("chat", "s1", Mode::View);
    r.ask(PhoneOp::ChatOpen {
        session: "s1".into(),
        auth,
        open_ctr,
    })
}

/// Ticks until chat turns arrive (the reader polls once a second).
fn turns(r: &mut Rig) -> Vec<terminator_relay_proto::chat::ChatTurn> {
    let deadline = Instant::now().checked_add(Duration::from_secs(10)).unwrap();
    while Instant::now() < deadline {
        let msgs = r.tick(0);
        let turns: Vec<_> = events(&msgs)
            .into_iter()
            .filter_map(|e| match e {
                DaemonEvent::ChatTurns { turns, .. } => Some(turns.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        if !turns.is_empty() {
            return turns;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("no chat turns");
}

#[test]
fn chat_reads_only_hook_reported_session_id() {
    let mut r = rig(Scope::View, true);
    let _dir = codex_fixture(&r);
    assert_eq!(
        response(&open_chat(&mut r)).error.as_deref(),
        Some(term_code::NO_CHAT),
        "no id reported: no chat, even with a file there"
    );
    relock(&r.f.shared.state).agents[0].provider_session_id = Some(ID.into());
    let opened = open_chat(&mut r);
    let open = response(&opened).opened.clone().unwrap();
    assert_eq!(open.agent.as_deref(), Some("codex"));
    let turns = turns(&mut r);
    assert_eq!(turns[0].role, Role::User);
    assert_eq!(turns[0].text.as_deref(), Some("Add a test"));
    assert!(turns.iter().any(|t| t.role == Role::Diff));
    assert!(r.f.typed().is_empty(), "chat types nothing");
    r.reconnect();
    let back = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert!(
        events(&back)
            .iter()
            .any(|e| matches!(e, DaemonEvent::ChatTurns { turns, .. } if !turns.is_empty())),
        "a resumed chat gets every kept turn again"
    );
}

#[test]
fn chat_opens_for_a_connor_terminal() {
    let mut r = rig(Scope::View, true);
    let dir = tempfile::tempdir().unwrap();
    let threads = dir.path().join("proj-ab12").join("threads");
    std::fs::create_dir_all(&threads).unwrap();
    std::fs::write(
        threads.join(format!("{ID}.jsonl")),
        [
            r#"{"type":"header","id":"t-1"}"#,
            r#"{"type":"message","message":{"role":"user","content":[{"type":"text","text":"Add hooks"}]}}"#,
            r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"Added."}]}}"#,
            "", // The reader waits for a line's newline.
        ]
        .join("\n"),
    )
    .unwrap();
    relock(&r.f.shared.remote_relay.hub)
        .chats()
        .set_roots(Roots {
            connor_repos: Some(dir.path().to_path_buf()),
            ..Roots::default()
        });
    {
        let mut state = relock(&r.f.shared.state);
        state.agents[0].kind = "connor".into();
        state.agents[0].provider_session_id = Some(ID.into());
    }
    let hosts = r.ask(PhoneOp::HostsInfo);
    assert!(
        response(&hosts)
            .hosts
            .as_ref()
            .unwrap()
            .sessions
            .iter()
            .any(|s| s.id == "s1" && s.chat),
        "a Connor terminal offers the phone chat"
    );
    let opened = open_chat(&mut r);
    assert_eq!(response(&opened).error, None);
    assert_eq!(
        response(&opened).opened.clone().unwrap().agent.as_deref(),
        Some("connor")
    );
    let turns = turns(&mut r);
    assert_eq!(turns[0].role, Role::User);
    assert_eq!(turns[0].text.as_deref(), Some("Add hooks"));
    assert_eq!(turns[1].text.as_deref(), Some("Added."));
}

#[test]
fn chat_send_is_refused_when_terminal_access_turns_off() {
    let mut r = rig(Scope::Control, true);
    let _dir = codex_fixture(&r);
    relock(&r.f.shared.state).agents[0].provider_session_id = Some(ID.into());
    let open = response(&open_chat(&mut r)).opened.clone().unwrap();
    r.terminal = false;
    let reply = r.ask(PhoneOp::ChatSend {
        chat: open.stream,
        text: "hello".into(),
        submit: false,
        state: "waiting_input".into(),
    });
    assert_eq!(
        response(&reply).error.as_deref(),
        Some(term_code::FORBIDDEN)
    );
    assert_eq!(r.f.typed().len(), 0);
}

#[test]
fn review_sessions_refuse_term_and_chat_open() {
    let mut r = rig(Scope::Control, true);
    let _dir = codex_fixture(&r);
    relock(&r.f.shared.state).agents[0].provider_session_id = Some(ID.into());
    relock(&r.f.shared.state)
        .sessions
        .iter_mut()
        .find(|s| s.id == "s1")
        .unwrap()
        .review = true;
    let term = r.open(Mode::View);
    assert_eq!(
        response(&term).error.as_deref(),
        Some("not_found"),
        "review session cannot open a terminal"
    );
    let chat = open_chat(&mut r);
    assert_eq!(
        response(&chat).error.as_deref(),
        Some("not_found"),
        "review session cannot open a chat"
    );
    let hosts = r.ask(PhoneOp::HostsInfo);
    assert!(
        response(&hosts)
            .hosts
            .as_ref()
            .unwrap()
            .sessions
            .iter()
            .all(|s| s.id != "s1"),
        "review session stays hidden from hosts_info"
    );
}

#[test]
fn chat_tail_stops_when_closed() {
    let mut r = rig(Scope::View, true);
    let _dir = codex_fixture(&r);
    relock(&r.f.shared.state).agents[0].provider_session_id = Some(ID.into());
    let open = response(&open_chat(&mut r)).opened.clone().unwrap();
    turns(&mut r);
    assert!(relock(&r.f.shared.remote_relay.hub).chats().running());
    assert!(response(&r.ask(PhoneOp::ChatClose { chat: open.stream })).ok);
    let deadline = Instant::now() + Duration::from_secs(5);
    while relock(&r.f.shared.remote_relay.hub).chats().running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !relock(&r.f.shared.remote_relay.hub).chats().running(),
        "the reader thread ended"
    );
}
