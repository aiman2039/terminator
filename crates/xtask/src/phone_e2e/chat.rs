//! Agent chat over the relay: the conversation file found by the
//! hook-reported provider session id, and the composer without Enter.
use super::fixture::{Daemon, claude_payload};
use super::phone::Phone;
use super::step;
use anyhow::{Context, Result, ensure};
use std::time::Duration;
use terminator_relay_proto::app::{DaemonEvent, PhoneOp};
use terminator_relay_proto::term::Mode;

const CONVERSATION: &str = "chat-fixture-1";

pub fn run(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    d.transcript(CONVERSATION)?;
    let cwd = d.project_path()?;
    let sid = d.agent(&claude_payload("Stop", CONVERSATION, &cwd, None))?;
    d.h.wait(
        |s| {
            s["agents"].as_array().is_some_and(|agents| {
                agents
                    .iter()
                    .any(|a| a["session_id"] == sid.as_str() && a["state"] == "completed")
            })
        },
        10,
    )?;
    let hosts = phone.ask(PhoneOp::HostsInfo)?.hosts.context("hosts_info")?;
    let listed = hosts
        .sessions
        .iter()
        .find(|s| s.id == sid)
        .context("agent session not listed")?;
    ensure!(listed.chat, "the session offers no chat: {listed:?}");

    let opened = phone.open("chat", &sid, Mode::View)?;
    ensure!(opened.ok, "chat_open refused: {opened:?}");
    let chat = opened.opened.context("opened")?.stream;
    let texts: Vec<String> = phone.event(10, |e| match e {
        DaemonEvent::ChatTurns { chat: c, turns, .. } if *c == chat => Some(
            turns
                .iter()
                .filter_map(|t| t.text.clone())
                .collect::<Vec<_>>(),
        ),
        _ => None,
    })?;
    for want in ["CHAT_FIXTURE_QUESTION", "CHAT_FIXTURE_ANSWER"] {
        ensure!(
            texts.iter().any(|t| t.contains(want)),
            "chat lacks {want}: {texts:?}"
        );
    }
    step("chat_open reads the fixture conversation by hook-reported id");

    let stale = phone.ask(PhoneOp::ChatSend {
        chat,
        text: "CHAT_STALE".into(),
        submit: false,
        state: "waiting_input".into(),
    })?;
    ensure!(
        stale.error.as_deref() == Some("stale"),
        "chat_send with an old state was not stale: {stale:?}"
    );
    let sent = phone.ask(PhoneOp::ChatSend {
        chat,
        text: "CHAT_SEND_PROOF".into(),
        submit: false,
        state: "completed".into(),
    })?;
    ensure!(sent.ok, "chat_send refused: {sent:?}");
    d.wait_screen(&sid, "the chat text", |s| s.contains("CHAT_SEND_PROOF"))?;
    std::thread::sleep(Duration::from_millis(500));
    let screen = d.screen(&sid)?;
    ensure!(
        !screen.contains("CHAT_STALE"),
        "a stale chat_send typed text"
    );
    let tail = screen
        .rsplit_once("CHAT_SEND_PROOF")
        .map_or("", |(_, rest)| rest)
        .trim();
    ensure!(tail.is_empty(), "chat_send without submit added {tail:?}");
    step("chat_send without submit types no Enter; a stale state types nothing");
    Ok(())
}
