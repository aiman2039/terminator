//! Terminal streams (`remote-terminal-v1`): scopes, snapshot and live
//! output, typed keys, paste without Enter, and the desktop size owner.
use super::fixture::Daemon;
use super::phone::Phone;
use super::{deadline, step};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::time::{Duration, Instant};
use terminator_relay_proto::app::{PhoneOp, Response};
use terminator_relay_proto::term::Mode;
use terminator_relay_proto::term::binary::flags;

pub fn set_scope(d: &Daemon, phone: &Phone, scope: &str) -> Result<()> {
    d.relay(json!({"SetScope": {"id": phone.device_id()?, "scope": scope}}))?;
    Ok(())
}

fn refused(reply: &Response, code: &str, what: &str) -> Result<()> {
    ensure!(
        !reply.ok && reply.error.as_deref() == Some(code),
        "{what} was not refused with {code}: {reply:?}"
    );
    Ok(())
}

/// Opens a stream and waits for its whole snapshot.
fn open(phone: &mut Phone, sid: &str, mode: Mode) -> Result<u32> {
    let reply = phone.open("term", sid, mode)?;
    ensure!(reply.ok, "term_open {mode:?} refused: {reply:?}");
    let stream = reply.opened.context("no opened")?.stream;
    let until = deadline(Duration::from_secs(10));
    while !phone
        .outputs
        .iter()
        .any(|o| o.stream == stream && o.flags & flags::SNAPSHOT_END != 0)
    {
        if Instant::now() >= until {
            bail!("no snapshot for stream {stream}");
        }
        phone.pump(deadline(Duration::from_millis(100)))?;
    }
    ensure!(
        phone
            .outputs
            .iter()
            .any(|o| o.stream == stream && o.flags & flags::SNAPSHOT_START != 0),
        "snapshot had no start frame"
    );
    Ok(stream)
}

pub fn run(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    let sid = d.shell()?;
    d.wait_screen(&sid, "a prompt", |s| s.contains('$'))?;
    refused(
        &phone.open("term", &sid, Mode::View)?,
        "forbidden",
        "Notices scope term_open",
    )?;
    step("scope Notices refuses term_open");

    set_scope(d, phone, "view")?;
    let hosts = phone.ask(PhoneOp::HostsInfo)?;
    let info = hosts.hosts.context("hosts_info result")?;
    ensure!(info.scope == "view", "scope {}", info.scope);
    ensure!(
        info.sessions.iter().any(|s| s.id == sid),
        "hosts_info lacks the shell"
    );
    let view = open(phone, &sid, Mode::View)?;
    d.send(&sid, "echo VIEW_PROOF_$((1+1))", true)?;
    phone.wait_output(view, "VIEW_PROOF_2", 10)?;
    step("scope View: signed term_open, snapshot, live output");

    phone.keys(view, b"echo NOPE_$((2+2))\r")?;
    let paste = phone.ask(PhoneOp::TermPaste {
        stream: view,
        text: "echo NOPE_PASTE".into(),
    })?;
    refused(&paste, "forbidden", "View paste")?;
    std::thread::sleep(Duration::from_millis(700));
    let screen = d.screen(&sid)?;
    ensure!(
        !screen.contains("NOPE_"),
        "View input reached the shell:\n{screen}"
    );
    step("scope View refuses keys and paste");

    set_scope(d, phone, "control")?;
    let control = open(phone, &sid, Mode::Control)?;
    phone.keys(control, b"echo KEY_PROOF_$((3+3))\r")?;
    phone.wait_output(control, "KEY_PROOF_6", 10)?;
    d.wait_screen(&sid, "KEY_PROOF_6", |s| s.contains("KEY_PROOF_6"))?;
    step("scope Control: typed keys reach the shell");

    let pasted = phone.ask(PhoneOp::TermPaste {
        stream: control,
        text: "echo PASTE_PROOF_$((4+4))".into(),
    })?;
    ensure!(pasted.ok, "paste refused: {pasted:?}");
    d.wait_screen(&sid, "the pasted line", |s| {
        s.contains("PASTE_PROOF_$((4+4))")
    })?;
    std::thread::sleep(Duration::from_millis(700));
    let screen = d.screen(&sid)?;
    ensure!(
        !screen.contains("PASTE_PROOF_8"),
        "paste ran (Enter added):\n{screen}"
    );
    phone.keys(control, b"\x15")?; // Ctrl-U clears the pasted line.
    step("paste is typed without Enter");

    resize(d, phone, &sid, control)?;
    Ok(())
}

/// A phone may resize only while no desktop pane is attached.
fn resize(d: &Daemon, phone: &mut Phone, sid: &str, stream: u32) -> Result<()> {
    let ask = |phone: &mut Phone| {
        phone.ask(PhoneOp::TermResize {
            stream,
            rows: 30,
            cols: 90,
        })
    };
    let free = ask(phone)?;
    ensure!(free.ok, "resize without a desktop pane refused: {free:?}");
    let session = json!({"id": sid});
    let attach = d.h.attach(&session)?;
    // The daemon notes the attach on its next tick.
    let until = deadline(Duration::from_secs(5));
    loop {
        let reply = ask(phone)?;
        if reply.error.as_deref() == Some("size_owned") {
            break;
        }
        if Instant::now() >= until {
            bail!("resize was not refused while a desktop pane is attached: {reply:?}");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    drop(attach);
    step("term_resize refused (size_owned) while a desktop attach exists");
    Ok(())
}
