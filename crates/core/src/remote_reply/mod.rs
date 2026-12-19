//! Remote approve and reply from a phone (`remote-reply-v1`).
//!
//! The daemon can serve one small page on `127.0.0.1` only. The user brings
//! their own tunnel (Tailscale, `ssh -L`, Cloudflare Tunnel); Terminator
//! has no TLS and never binds a LAN address. The page talks to an
//! allowlisted API: list notices, peek a screen, type a reply without
//! Enter, dismiss and snooze. It is off by default, and so is notice text.
use serde::{Deserialize, Serialize};

pub use crate::ssh::sign_in::Secret;

/// The daemon serves the phone page and answers [`Control`] requests.
pub const CAPABILITY: &str = "remote-reply-v1";
/// The loopback port the page listens on by default.
pub const DEFAULT_PORT: u16 = 8787;
/// Longest reply text, in bytes, after control and invisible characters are removed.
pub const MAX_REPLY_BYTES: usize = 2048;
/// How long a pairing code stays valid.
pub const CODE_TTL_SECS: u64 = 300;
/// Most extra Host names (tunnel names) the listener accepts.
pub const MAX_HOSTS: usize = 8;

/// Settings of the phone page. Every field is off or empty by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Serve the page on `127.0.0.1:port`.
    pub enabled: bool,
    pub port: u16,
    /// Show the notice text (it can hold the agent's question).
    pub include_text: bool,
    /// Host names a tunnel sends besides `127.0.0.1` and `localhost`,
    /// for example `laptop.tailnet.ts.net`.
    pub hosts: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
            include_text: false,
            hosts: Vec::new(),
        }
    }
}

impl Options {
    /// Why these options cannot be saved, if they cannot.
    pub fn problem(&self) -> Option<&'static str> {
        if self.port < 1024 {
            return Some("Phone page port must be 1024–65535");
        }
        if self.hosts.len() > MAX_HOSTS || !self.hosts.iter().all(|h| valid_host(h)) {
            return Some("Tunnel host names must be at most 8 names of letters, digits, '.', '-'");
        }
        None
    }

    /// Whether a request's `Host` header names this listener: loopback on
    /// the configured port, or one of the tunnel names (with or without a
    /// port). Comparison ignores ASCII case.
    pub fn host_allowed(&self, host: &str) -> bool {
        let host = host.trim().to_ascii_lowercase();
        let port = self.port;
        let loopback = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        if loopback.contains(&host) {
            return true;
        }
        let name = host.rsplit_once(':').map_or(host.as_str(), |(name, port)| {
            if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
                name
            } else {
                host.as_str()
            }
        });
        self.hosts.iter().any(|h| h.eq_ignore_ascii_case(name))
    }
}

/// A DNS name: 1–253 bytes of letters, digits, `.` and `-`.
fn valid_host(host: &str) -> bool {
    (1..=253).contains(&host.len())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// GUI requests about pairing (`Request::RemoteReply`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Control {
    /// A new one-time pairing code. It replaces an unused earlier code.
    Pair,
    /// Paired devices and the listener status.
    Devices,
    /// Forget one device; its token stops working at once.
    Revoke { id: String },
}

/// The daemon's answer to a [`Control`] request.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    /// `code` is valid once, until `expires` (Unix seconds).
    Pairing {
        code: Secret,
        expires: u64,
    },
    Status(Status),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The bound address while the page is served.
    pub listening: Option<String>,
    /// Why the listener is not running although it is enabled.
    pub error: Option<String>,
    pub devices: Vec<Device>,
}

/// A paired phone. Its token is never part of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created: u64,
    /// Last authenticated request since this daemon started.
    #[serde(default)]
    pub last_seen: Option<u64>,
}

/// Reply text as one line: control and invisible format/BiDi characters
/// (line breaks and escape included) are removed. `None` when nothing is
/// left or the text is longer than [`MAX_REPLY_BYTES`].
pub fn clean_reply(text: &str) -> Option<String> {
    let clean = terminator_relay_proto::text::remove_control_and_invisible(text);
    (!clean.trim().is_empty() && clean.len() <= MAX_REPLY_BYTES).then_some(clean)
}

#[cfg(test)]
mod tests;
