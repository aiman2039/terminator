//! The relay worker: one blocking WSS socket (tungstenite over rustls with
//! the platform verifier), reconnect with backoff, and the engine between.
use anyhow::{Context, Result, anyhow};
use rustls_platform_verifier::BuilderVerifierExt;
use std::io::ErrorKind;
use std::sync::{Arc, Weak, atomic::Ordering};
use std::time::{Duration, Instant};
use terminator_core::policy::EffectivePolicy;
use terminator_core::remote_relay::{Connection, Pairing};
use terminator_relay_proto::frame::MAX_FRAME;
use terminator_relay_proto::pairing::room_ws_url;
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

use super::dialer::{self, Dialer};
use super::engine::{Ctx, Engine, Out};
use super::gateway;
use super::now_ms;
use super::ops::SharedHost;
use super::stream::{self, Stream};
use crate::server::{Shared, relock};

/// Socket read timeout: how often the worker looks at commands and notices.
const POLL: Duration = Duration::from_millis(250);
/// The read timeout while a phone stream or chat is open.
const FAST_POLL: Duration = Duration::from_millis(20);
/// The relay answers the text `ping` with `pong` without waking up.
const PING_EVERY: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_mins(1);
/// A write that stays blocked this long ends the socket so the worker
/// reconnects instead of holding an unbounded tungstenite write buffer.
const WRITE_STALL_DEADLINE: Duration = Duration::from_secs(15);
/// Backstop on tungstenite's write buffer.
const MAX_WRITE_BUFFER: usize = 512 * 1024;

type Socket = WebSocket<Stream>;

/// Tracks how long writes have been blocked since the last successful flush.
#[derive(Default)]
struct WriteStall {
    since: Option<Instant>,
}

impl WriteStall {
    /// Check before each send/flush attempt.
    fn check(&self, now: Instant) -> Result<()> {
        if let Some(since) = self.since
            && now.saturating_duration_since(since) >= WRITE_STALL_DEADLINE
        {
            return Err(anyhow!("Relay write stalled for too long"));
        }
        Ok(())
    }

    /// A send or flush hit WouldBlock/TimedOut.
    fn blocked(&mut self, now: Instant) -> Result<()> {
        self.since.get_or_insert(now);
        self.check(now)
    }

    /// Only a full flush success clears the stall.
    fn flushed(&mut self) {
        self.since = None;
    }
}

struct Link {
    socket: Socket,
    url: String,
    dialer: Dialer,
    pinged: Instant,
    /// The read timeout now set.
    poll: Duration,
    stall: WriteStall,
}

/// Runs until the daemon shuts down.
pub(super) fn run(weak: &Weak<Shared>) {
    let mut engine: Option<Engine> = None;
    let mut link: Option<Link> = None;
    let mut backoff = Duration::from_secs(1);
    let mut retry_at = Instant::now();
    loop {
        let Some(shared) = weak.upgrade() else { break };
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        let service = &shared.remote_relay;
        let effective = EffectivePolicy::load();
        let policy_changed = service.sync_policy(&effective);
        if !relay_allowed(&shared, &mut engine, &mut link, &effective.policy) {
            stop_if_policy_changed(policy_changed, &shared);
            drop(shared);
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let mut options = relock(&shared.state).settings.remote_relay.clone();
        effective.policy.apply_to_relay_options(&mut options);
        let Some(selected_dialer) = selected_dialer(service, &effective) else {
            stop_if_policy_changed(policy_changed, &shared);
            drop(shared);
            std::thread::sleep(POLL);
            continue;
        };
        let Some(engine) = ensure_engine(service, &mut engine) else {
            stop_if_policy_changed(policy_changed, &shared);
            drop(shared);
            std::thread::sleep(MAX_BACKOFF);
            continue;
        };
        if link
            .as_ref()
            .is_some_and(|l| l.url != options.relay_url || l.dialer != selected_dialer)
        {
            link = None;
            engine.disconnected(service, &shared);
        }
        if link.is_none() && Instant::now() >= retry_at {
            service.set_connection(Connection::Connecting, None);
            match open(&options.relay_url, engine, &selected_dialer) {
                Ok(opened) => link = Some(opened),
                Err(error) => {
                    service.set_connection(Connection::Connecting, Some(format!("{error:#}")));
                    retry_at = schedule_retry(&mut backoff);
                }
            }
        }
        let Some(active) = link.as_mut() else {
            stop_if_policy_changed(policy_changed, &shared);
            // Pairing commands wait in the engine until the relay answers.
            drop(shared);
            std::thread::sleep(POLL);
            continue;
        };
        let host = SharedHost(Arc::clone(&shared));
        let ctx = Ctx {
            service,
            host: &host,
            include_text: options.include_text,
            terminal: options.terminal,
            now_ms: now_ms(),
        };
        if policy_changed {
            engine.policy_changed(&ctx);
        }
        match step(active, engine, ctx) {
            Ok(()) if engine.ready() => backoff = Duration::from_secs(1),
            Ok(()) => {}
            Err(error) => {
                link = None;
                engine.disconnected(service, &shared);
                service.set_connection(Connection::Connecting, Some(format!("{error:#}")));
                retry_at = schedule_retry(&mut backoff);
            }
        }
    }
}

fn stop_if_policy_changed(changed: bool, shared: &Arc<Shared>) {
    if changed {
        let _ = gateway::stop(shared, None, (false, false, "", now_ms()));
    }
}

fn ensure_engine<'a>(
    service: &super::Service,
    engine: &'a mut Option<Engine>,
) -> Option<&'a mut Engine> {
    if engine.is_none() {
        match service.identity() {
            Ok(identity) => *engine = Some(Engine::new(identity)),
            Err(error) => {
                service.set_connection(Connection::Off, Some(format!("{error:#}")));
                return None;
            }
        }
    }
    engine.as_mut()
}

fn selected_dialer(service: &super::Service, effective: &EffectivePolicy) -> Option<Dialer> {
    match dialer::select(effective) {
        Ok(dialer) => Some(dialer),
        Err(error) => {
            service.set_connection(Connection::Connecting, Some(format!("{error:#}")));
            None
        }
    }
}

fn schedule_retry(backoff: &mut Duration) -> Instant {
    let retry_at = Instant::now()
        .checked_add(*backoff)
        .unwrap_or_else(Instant::now);
    *backoff = backoff.saturating_mul(2).min(MAX_BACKOFF);
    retry_at
}

/// Only the active generation holds the relay room. A draining generation
/// keeps its sessions but must not replace the active daemon's socket
/// (close 4000) or serve the same identity.
fn relay_allowed(
    shared: &Arc<Shared>,
    engine: &mut Option<Engine>,
    link: &mut Option<Link>,
    policy: &terminator_core::policy::Policy,
) -> bool {
    let owned = shared.relay_owner.load(Ordering::Acquire);
    let allowed = owned && (link.is_some() || catalog_owner(shared)) && {
        let mut options = relock(&shared.state).settings.remote_relay.clone();
        policy.apply_to_relay_options(&mut options);
        options.enabled && options.problem().is_none() && policy.relay_allowed(&options.relay_url)
    };
    if !allowed {
        turn_off(shared, engine, link);
    }
    allowed
}

/// Direct proof of active ownership, used before a connect or reconnect.
pub(crate) fn catalog_owner(shared: &Shared) -> bool {
    let Some(root) = &shared.catalog_paths else {
        return true;
    };
    let generation = relock(&shared.state).generation.clone();
    terminator_core::generations::Catalog::open(root)
        .and_then(|catalog| catalog.active())
        .is_ok_and(|active| active.as_deref() == Some(generation.as_str()))
}

/// Clears phone streams when a generation loses the relay socket.
pub(super) fn cleanup_streams(shared: &Arc<Shared>) {
    if shared.relay_owner.load(Ordering::Acquire) && catalog_owner(shared) {
        // The active generation turned the relay off: clear streams of every
        // live generation, not only its own hub.
        super::gateway::all_gone(shared, now_ms());
    } else {
        // Only this draining generation lost its socket; another active
        // generation's streams must stay live.
        let now = now_ms();
        let service = &shared.remote_relay;
        let env = super::terminal::Env {
            shared,
            service,
            enabled: false,
            include_text: false,
            room: "",
            now_ms: now,
            deadline_ms: 0,
        };
        let mut hub = relock(&service.hub);
        hub.all_gone(shared, now);
        hub.publish(&env);
    }
}

fn turn_off(shared: &Arc<Shared>, engine: &mut Option<Engine>, link: &mut Option<Link>) {
    let service = &shared.remote_relay;
    service.review.cancel_all();
    super::gateway::cancel_all_reviews(shared);
    if engine.is_some() {
        cleanup_streams(shared);
    }
    if let Some(mut old) = link.take() {
        let _ = old.socket.close(None);
        let _ = old.socket.flush();
    }
    *engine = None;
    service.clear_push_notices();
    service.take_commands();
    service.set_connection(Connection::Off, None);
    let mut view = relock(&service.view);
    if matches!(
        view.pairing,
        Pairing::Waiting { .. } | Pairing::Confirm { .. }
    ) {
        view.pairing = Pairing::Idle;
    }
}

/// Reads what arrived, runs the engine and writes its frames.
fn step(link: &mut Link, engine: &mut Engine, mut ctx: Ctx<'_>) -> Result<()> {
    for _ in 0..64 {
        let message = match link.socket.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                break;
            }
            Err(error) => return Err(anyhow!("Relay connection ended: {error}")),
        };
        ctx.now_ms = now_ms();
        match message {
            Message::Text(text) => engine.on_text(text.as_str(), &ctx),
            Message::Binary(bytes) => engine.on_binary(&bytes, &ctx),
            Message::Close(frame) => {
                let reason = frame
                    .map(|f| format!(" ({})", u16::from(f.code)))
                    .unwrap_or_default();
                return Err(anyhow!("The relay closed the connection{reason}"));
            }
            _ => {}
        }
    }
    ctx.now_ms = now_ms();
    engine.tick(&ctx);
    if link.pinged.elapsed() >= PING_EVERY {
        link.pinged = Instant::now();
        send(link, Message::text("ping"))?;
    }
    for out in engine.take_outbox() {
        let message = match out {
            Out::Text(text) => Message::text(text),
            Out::Binary(bytes) => Message::binary(bytes),
        };
        send(link, message)?;
    }
    let poll = if engine.busy() { FAST_POLL } else { POLL };
    if link.poll != poll {
        link.socket.get_ref().set_read_timeout(Some(poll))?;
        link.poll = poll;
    }
    flush(link)
}

/// A write that would block stays queued in tungstenite for the next flush,
/// but only until the write-stall deadline.
fn send(link: &mut Link, message: Message) -> Result<()> {
    let now = Instant::now();
    link.stall.check(now)?;
    match link.socket.send(message) {
        Ok(()) => Ok(()),
        Err(tungstenite::Error::Io(e)) if would_block(&e) => link.stall.blocked(Instant::now()),
        Err(error) => Err(anyhow!("Relay write failed: {error}")),
    }
}

fn flush(link: &mut Link) -> Result<()> {
    let now = Instant::now();
    link.stall.check(now)?;
    match link.socket.flush() {
        Ok(()) => {
            link.stall.flushed();
            Ok(())
        }
        Err(tungstenite::Error::Io(e)) if would_block(&e) => link.stall.blocked(Instant::now()),
        Err(error) => Err(anyhow!("Relay write failed: {error}")),
    }
}

fn would_block(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// Connects to `RELAY/v1/rooms/ROOM/ws`. The relay's challenge arrives as
/// the first frame and the engine answers it.
fn open(relay_url: &str, engine: &mut Engine, dialer: &Dialer) -> Result<Link> {
    let loopback = stream::loopback_url(relay_url, engine.room_id());
    let plain = loopback.is_some();
    let url = match loopback {
        Some(url) => url,
        None => room_ws_url(relay_url, engine.room_id()).map_err(|e| anyhow!("{e}"))?,
    };
    let parsed = url::Url::parse(&url)?;
    let host = parsed
        .host_str()
        .context("Relay URL has no host")?
        .to_owned();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let io = dialer.connect_checked(&host, port, plain)?;
    io.set_read_timeout(Some(dialer.timeout()))?;
    io.set_write_timeout(Some(dialer.timeout()))?;
    let stream = if plain {
        Stream::Plain(io)
    } else {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_platform_verifier()?
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(host)?;
        let tls = rustls::ClientConnection::new(Arc::new(config), name)?;
        Stream::Tls(Box::new(rustls::StreamOwned::new(tls, io)))
    };
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME))
        .max_write_buffer_size(MAX_WRITE_BUFFER);
    let (socket, _) = tungstenite::client::client_with_config(url.as_str(), stream, Some(limits))
        .map_err(|error| match error {
        tungstenite::HandshakeError::Failure(error) => anyhow!("Relay handshake failed: {error}"),
        tungstenite::HandshakeError::Interrupted(_) => anyhow!("Relay handshake timed out"),
    })?;
    socket.get_ref().connected();
    socket.get_ref().set_read_timeout(Some(POLL))?;
    Ok(Link {
        socket,
        url: relay_url.to_owned(),
        dialer: dialer.clone(),
        pinged: Instant::now(),
        poll: POLL,
        stall: WriteStall::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_write_is_allowed_until_the_stall_deadline_and_clears_on_flush() {
        let start = Instant::now();
        let mut stall = WriteStall::default();
        stall.blocked(start).unwrap();
        assert!(stall.check(start + Duration::from_secs(14)).is_ok());
        assert!(stall.blocked(start + Duration::from_secs(15)).is_err());
        stall.flushed();
        assert!(stall.check(start + Duration::from_secs(20)).is_ok());
        // A successful send (no flush success) does not clear the deadline.
        stall.blocked(start + Duration::from_secs(21)).unwrap();
        assert!(stall.check(start + Duration::from_secs(37)).is_err());
    }
}
