//! `cargo xtask phone-e2e`: the iPhone relay stack end to end without an
//! iPhone or Xcode. A local relay (`wrangler dev`, no account, no deploy),
//! an isolated daemon (`TERMINATOR_DATA_DIR`, debug loopback relay switch)
//! and a software phone made with `relay-proto` (P-256 key in memory in
//! place of the Secure Enclave). Every process it starts is stopped by pid
//! (the relay by its process group) when a run ends, also on failure.
mod chat;
mod fixture;
mod permission;
mod phone;
mod relay;
mod terminal;

use anyhow::{Context, Result, bail, ensure};
use fixture::Daemon;
use phone::{Hello, Phone, Qr};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{DaemonEvent, PhoneOp};
use terminator_relay_proto::control::CLOSE_REVOKED;

/// `now + after`, saturating.
pub fn deadline(after: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(after).unwrap_or(now)
}

/// Runs the whole check `runs` times, each with a fresh relay and daemon
/// in a new folder under `parent`.
pub fn run(parent: &Path, runs: u32) -> Result<()> {
    std::fs::create_dir_all(parent)?;
    for round in 1..=runs {
        let started = Instant::now();
        once(parent).with_context(|| format!("phone-e2e run {round}"))?;
        println!(
            "phone-e2e run {round}/{runs} passed in {:.1}s",
            started.elapsed().as_secs_f32()
        );
    }
    Ok(())
}

fn once(parent: &Path) -> Result<()> {
    let work = tempfile::Builder::new().prefix("pe-").tempdir_in(parent)?;
    let relay = relay::Relay::start(work.path())?;
    let mut daemon = Daemon::start(work.path())?;
    let result = steps(&relay, &mut daemon);
    if result.is_err() {
        // Keep the logs and the daemon state of a failed run for reading.
        let root = &daemon.h.root;
        for name in ["daemon.log", "relay-audit.log"] {
            let _ = std::fs::copy(root.join(name), work.path().join(name));
        }
        if let Ok(state) = daemon.h.state() {
            let _ = std::fs::write(work.path().join("state.json"), state.to_string());
        }
        eprintln!("kept {}", work.keep().display());
    }
    // `daemon` (sessions, then the daemon by pid) and `relay` (its process
    // group) stop when they drop, in that order.
    drop(daemon);
    drop(relay);
    result
}

fn steps(relay: &relay::Relay, d: &mut Daemon) -> Result<()> {
    d.relay_settings(&relay.url(), true)?;
    d.wait_status("connected", |s| s["connection"] == "Connected")?;
    let signer = LocalSigner::generate();
    let (qr, mut phone) = pair(d, &signer)?;
    step("pairing: QR secret, same 6-digit code, Approve");
    notices(&mut phone)?;
    permission::run(d, &mut phone)?;
    terminal::run(d, &mut phone)?;
    chat::run(d, &mut phone)?;
    push_error_keeps_connection(d, &mut phone)?;
    audit_has_no_typed_text(d)?;
    revoke(d, &qr, &signer, phone)?;
    Ok(())
}

pub fn step(name: &str) {
    println!("  ok  {name}");
}

/// Pair, Approve with the code both sides show, then connect as a device.
fn pair(d: &Daemon, signer: &LocalSigner) -> Result<(Qr, Phone)> {
    let reply = d.relay(json!("Pair"))?;
    let url = reply.get("pairing_url").and_then(Value::as_str);
    let qr = Qr::parse(url.context("pairing url")?)?;
    // The worker sends the pairing slot to the relay on its next tick.
    let mut pairing =
        retry(|| Phone::connect(&qr, &Hello::Pairing(&qr.secret), signer, "E2E iPhone"))?;
    let status = d.wait_status("confirm", |s| s["pairing"].get("Confirm").is_some())?;
    let sas = status
        .pointer("/pairing/Confirm/sas")
        .and_then(Value::as_str)
        .unwrap_or_default();
    ensure!(sas == pairing.sas, "codes differ: {sas} vs {}", pairing.sas);
    let wrong = if sas == "000000" { "111111" } else { "000000" };
    ensure!(
        d.relay(json!({"Approve": {"code": wrong}})).is_err(),
        "Approve took a wrong code"
    );
    d.relay(json!({"Approve": {"code": sas}}))?;
    pairing.event(10, |e| match e {
        DaemonEvent::Paired { push_key } => Some(push_key.clone()),
        _ => None,
    })?;
    d.wait_status("paired", |s| {
        s["devices"].as_array().is_some_and(|d| d.len() == 1)
    })?;
    pairing.close();
    // The relay stores the new device list a moment after Approve.
    let phone = retry(|| Phone::connect(&qr, &Hello::Device(signer), signer, ""))?;
    Ok((qr, phone))
}

/// Retries a relay connect for a few seconds.
fn retry<T>(mut connect: impl FnMut() -> Result<T>) -> Result<T> {
    let until = deadline(Duration::from_secs(10));
    loop {
        match connect() {
            Ok(value) => return Ok(value),
            Err(e) if Instant::now() < until => {
                eprintln!("  connect retry: {e:#}");
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => return Err(e),
        }
    }
}

fn notices(phone: &mut Phone) -> Result<()> {
    phone.event(10, |e| {
        matches!(e, DaemonEvent::Notices { .. }).then_some(())
    })?;
    let listed = phone.ask(PhoneOp::List)?;
    ensure!(listed.ok, "list failed: {listed:?}");
    let caps = listed.capabilities.unwrap_or_default();
    for cap in [
        "permission-reply-v1",
        "relay-ping-v1",
        "remote-terminal-v1",
        "remote-terminal-reflow-v1",
        "remote-review-v1",
    ] {
        ensure!(caps.iter().any(|c| c == cap), "list lacks {cap}: {caps:?}");
    }
    let pong = phone.ask(PhoneOp::Ping)?;
    ensure!(pong.ok && pong.items.is_none(), "ping failed: {pong:?}");
    step("notices list with capabilities and ping");
    Ok(())
}

/// A relay `push_failed` (no APNs secrets) is not a lost connection.
fn push_error_keeps_connection(d: &mut Daemon, phone: &mut Phone) -> Result<()> {
    let token = "ab".repeat(32);
    let reply = phone.ask(PhoneOp::Apns { token })?;
    ensure!(reply.ok, "apns token refused: {reply:?}");
    let cwd = d.project_path()?;
    let payload = fixture::claude_payload("PermissionRequest", "push-1", &cwd, Some("true"));
    let sid = d.agent(&payload)?;
    d.wait_notice(&sid, "waiting_permission")?;
    d.wait_status("push error", |s| {
        s["error"]
            .as_str()
            .is_some_and(|e| e.contains("PushFailed"))
    })?;
    let status = d.status()?;
    ensure!(
        status.get("connection").is_some_and(|c| c == "Connected"),
        "a push error changed the connection: {status}"
    );
    step("push_failed keeps the relay connection");
    Ok(())
}

fn audit_has_no_typed_text(d: &Daemon) -> Result<()> {
    let path = d.h.root.join("relay-audit.log");
    let text = std::fs::read_to_string(&path).context("relay-audit.log")?;
    ensure!(text.contains("open"), "audit has no open: {text}");
    for secret in ["KEY_PROOF", "PASTE_PROOF", "CHAT_SEND_PROOF", "echo"] {
        ensure!(!text.contains(secret), "audit holds typed text {secret}");
    }
    step("relay-audit.log has opens and no typed text");
    Ok(())
}

fn revoke(d: &Daemon, qr: &Qr, signer: &LocalSigner, mut phone: Phone) -> Result<()> {
    let device = phone.device_id()?;
    let attached = |s: &Value| s["attached"].as_array().map_or(0, Vec::len);
    ensure!(attached(&d.status()?) > 0, "no stream open before revoke");
    d.relay(json!({"Revoke": {"id": device}}))?;
    let code = phone.wait_closed(10)?;
    ensure!(code == CLOSE_REVOKED, "revoke closed with {code}");
    d.wait_status("streams ended", |s| attached(s) == 0)?;
    match Phone::connect(qr, &Hello::Device(signer), signer, "") {
        Ok(_) => bail!("a revoked device connected"),
        Err(e) => ensure!(
            format!("{e:#}").contains("UnknownDevice"),
            "unexpected refusal: {e:#}"
        ),
    }
    step("revoke closes the socket (4001), ends streams, refuses the next connect");
    Ok(())
}
