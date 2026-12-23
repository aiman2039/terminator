//! Phone Allow/Deny (`permission-reply-v1`) against fake Claude Code agents.
use super::fixture::{Daemon, claude_payload};
use super::phone::Phone;
use super::step;
use anyhow::{Context, Result, ensure};
use std::time::Duration;
use terminator_relay_proto::app::{PhoneOp, Response};

/// The text the fake agent echoed after its `READY` line.
fn echoed(screen: &str) -> String {
    let after = screen.rsplit_once("READY").map_or("", |(_, rest)| rest);
    after.trim().to_owned()
}

/// A new fake agent that waits on a permission prompt; its session, the
/// notice and the prompt's hook event.
fn prompt(d: &mut Daemon, phone: &mut Phone, conversation: &str) -> Result<(String, String, u64)> {
    let cwd = d.project_path()?;
    let payload = claude_payload("PermissionRequest", conversation, &cwd, Some("ls -la"));
    let sid = d.agent(&payload)?;
    let notice = d.wait_notice(&sid, "waiting_permission")?;
    let listed = phone.ask(PhoneOp::List)?;
    let item = listed
        .items
        .unwrap_or_default()
        .into_iter()
        .find(|i| i.id == notice)
        .context("the notice is not in the phone list")?;
    let permission = item.permission.context("the phone was not offered Allow")?;
    ensure!(
        permission.tool == "Bash" && permission.summary.contains("ls -la"),
        "prompt summary is not from the hook input: {permission:?}"
    );
    Ok((sid, notice, permission.event_seq))
}

fn answer(phone: &mut Phone, allow: bool, notice: &str, event_seq: u64) -> Result<Response> {
    let notice = notice.to_owned();
    let auth = phone.permission_auth(allow, &notice, event_seq)?;
    phone.ask(if allow {
        PhoneOp::Allow {
            notice,
            event_seq,
            auth,
            details: String::new(),
        }
    } else {
        PhoneOp::Deny {
            notice,
            event_seq,
            auth,
        }
    })
}

pub fn run(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    allow(d, phone)?;
    stale(d, phone)?;
    deny(d, phone)?;
    Ok(())
}

fn allow(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    let (sid, notice, seq) = prompt(d, phone, "perm-allow")?;
    let peek = phone.ask(PhoneOp::Peek {
        notice: notice.clone(),
    })?;
    ensure!(
        peek.ok && peek.screen.as_deref().is_some_and(|s| s.contains("READY")),
        "peek did not return the screen: {peek:?}"
    );
    let reply = answer(phone, true, &notice, seq)?;
    ensure!(reply.ok, "allow refused: {reply:?}");
    let screen = d.wait_screen(&sid, "the allow key", |s| !echoed(s).is_empty())?;
    // Give a stray Enter time to show before the exact check.
    std::thread::sleep(Duration::from_millis(500));
    let screen = d.screen(&sid).unwrap_or(screen);
    ensure!(echoed(&screen) == "1", "allow typed {:?}", echoed(&screen));
    let again = answer(phone, true, &notice, seq)?;
    ensure!(
        again.error.as_deref() == Some("stale"),
        "a second answer was not stale: {again:?}"
    );
    step("Allow types exactly `1` (no Enter); a second answer is stale");
    Ok(())
}

fn stale(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    let (sid, notice, seq) = prompt(d, phone, "perm-stale")?;
    d.send(&sid, "x", false)?;
    d.wait_screen(&sid, "the typed x", |s| echoed(s) == "x")?;
    let reply = answer(phone, true, &notice, seq)?;
    ensure!(
        reply.error.as_deref() == Some("stale"),
        "allow after PTY input was not stale: {reply:?}"
    );
    std::thread::sleep(Duration::from_millis(500));
    let screen = d.screen(&sid)?;
    ensure!(
        echoed(&screen) == "x",
        "a stale allow typed {:?}",
        echoed(&screen)
    );
    step("Allow after PTY input is stale and types nothing");
    Ok(())
}

fn deny(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    let (sid, notice, seq) = prompt(d, phone, "perm-deny")?;
    let reply = answer(phone, false, &notice, seq)?;
    ensure!(reply.ok, "deny refused: {reply:?}");
    d.wait_screen(&sid, "the deny key", |s| !echoed(s).is_empty())?;
    std::thread::sleep(Duration::from_millis(500));
    let screen = d.screen(&sid)?;
    ensure!(echoed(&screen) == "^[", "deny typed {:?}", echoed(&screen));
    step("Deny types exactly Esc");
    Ok(())
}
