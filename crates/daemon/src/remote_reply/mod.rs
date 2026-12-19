//! Remote approve and reply from a phone (`remote-reply-v1`).
//!
//! Off by default. When Settings turn it on, a worker serves one page on
//! `127.0.0.1` only; the user reaches it through their own tunnel. The
//! worker starts and stops the listener as settings change, without
//! touching sessions. Requests need a paired device's bearer token.
pub(crate) mod api;
mod http;
mod pairing;
#[cfg(test)]
pub(crate) mod tests;

use anyhow::Result;
use std::{
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex, Weak, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};
use terminator_core::{
    now,
    remote_reply::{Control, Reply, Status},
};

use crate::server::{Shared, relock};
use pairing::Pairing;

/// Pairing state and listener status, shared by IPC and the page.
pub(crate) struct Service {
    pairing: Mutex<Pairing>,
    status: Mutex<Status>,
}

impl Service {
    /// `data` is the shared data directory: paired devices outlive a
    /// daemon generation.
    pub(crate) fn new(data: &Path) -> Self {
        Self {
            pairing: Mutex::new(Pairing::new(data)),
            status: Mutex::new(Status::default()),
        }
    }

    /// Answers a GUI pairing request.
    pub(crate) fn control(&self, control: Control) -> Result<Reply> {
        let mut pairing = relock(&self.pairing);
        match control {
            Control::Pair => {
                let (code, expires) = pairing.new_code(now())?;
                return Ok(Reply::Pairing { code, expires });
            }
            Control::Revoke { id } => pairing.revoke(&id)?,
            Control::Devices => {}
        }
        let mut status = relock(&self.status).clone();
        status.devices = pairing.devices();
        Ok(Reply::Status(status))
    }

    fn set_status(&self, listening: Option<SocketAddr>, error: Option<String>) {
        let mut status = relock(&self.status);
        status.listening = listening.map(|a| a.to_string());
        status.error = error;
    }
}

/// A running listener: its thread ends when `stop` is sent or dropped.
struct Server {
    port: u16,
    stop: tokio::sync::oneshot::Sender<()>,
    thread: thread::JoinHandle<()>,
}

impl Server {
    /// Binds `127.0.0.1:port` here, so a busy port is reported at once.
    fn start(shared: Weak<Shared>, port: u16) -> std::io::Result<(Self, SocketAddr)> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let thread = thread::Builder::new()
            .name("remote-reply".into())
            .spawn(move || http::serve(listener, shared, addr.port(), stopped))?;
        Ok((Self { port, stop, thread }, addr))
    }
}

/// Starts the worker that follows `Settings::remote_reply`.
pub(crate) fn start(shared: Weak<Shared>) {
    let _ = thread::Builder::new()
        .name("remote-reply-worker".into())
        .spawn(move || follow_settings(&shared));
}

fn follow_settings(weak: &Weak<Shared>) {
    let mut server: Option<Server> = None;
    let mut retry_at = Instant::now();
    loop {
        let Some(shared) = weak.upgrade() else { break };
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        let effective = terminator_core::policy::EffectivePolicy::load();
        let mut options = relock(&shared.state).settings.remote_reply.clone();
        effective.policy.apply_to_reply_options(&mut options);
        let wanted = options.enabled.then_some(options.port);
        let ended = server.as_ref().is_some_and(|s| s.thread.is_finished());
        if ended || server.as_ref().map(|s| s.port) != wanted {
            if let Some(old) = server.take() {
                let _ = old.stop.send(());
            }
            let error = ended.then(|| "The phone page stopped; retrying".to_owned());
            shared.remote_reply.set_status(None, error);
        }
        if let Some(port) = wanted
            && server.is_none()
            && Instant::now() >= retry_at
        {
            match Server::start(Arc::downgrade(&shared), port) {
                Ok((started, addr)) => {
                    shared.remote_reply.set_status(Some(addr), None);
                    server = Some(started);
                }
                Err(error) => {
                    // An older daemon generation may still hold the port.
                    let error = format!("Cannot listen on 127.0.0.1:{port}: {error}");
                    shared.remote_reply.set_status(None, Some(error));
                    retry_at = Instant::now()
                        .checked_add(Duration::from_secs(5))
                        .unwrap_or_else(Instant::now);
                }
            }
        }
        drop(shared);
        thread::sleep(Duration::from_secs(1));
    }
    if let Some(old) = server {
        let _ = old.stop.send(());
    }
}
