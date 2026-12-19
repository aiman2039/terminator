//! iPhone app over a relay (`remote-relay-v1`, `docs/PHONE_RELAY.md`).
//!
//! The daemon keeps one outbound WSS connection to the relay. Pairing needs a
//! QR code, a 6-digit code shown on the phone and typed on the computer, and an
//! explicit Approve on the desktop. Off by default, and so is notice text.
use serde::{Deserialize, Serialize};

pub mod gateway;
pub mod prompt;
pub mod terminal;
pub use crate::ssh::sign_in::Secret;
pub use gateway::{GatewayCall, GatewayCaller, GatewayOp, GatewayOut, GatewayReply};
pub use prompt::PromptSignal;
pub use terminal::{Attachment, AuditEntry, Scope};

/// The daemon runs the relay client and answers [`Control`] requests.
pub const CAPABILITY: &str = "remote-relay-v1";
/// Placeholder until the user types their own relay.
pub const DEFAULT_RELAY_URL: &str = "wss://relay.example.invalid";
const MAX_URL: usize = 512;

/// Settings of the iPhone app relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub enabled: bool,
    /// `wss://HOST[/base]`.
    pub relay_url: String,
    /// Put notice text in the app and in pushes.
    pub include_text: bool,
    /// Allow terminal and chat streams (`remote-terminal-v1`); each device
    /// also needs a scope above Notices.
    pub terminal: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            enabled: false,
            relay_url: DEFAULT_RELAY_URL.to_owned(),
            include_text: false,
            terminal: false,
        }
    }
}

/// Debug builds only: with `TERMINATOR_RELAY_DEV_LOOPBACK=1` in the
/// daemon's environment, the relay URL may be plain `ws://127.0.0.1:PORT`
/// (a local `wrangler dev`, used by `cargo xtask phone-e2e`). Release
/// builds never read the variable and accept only `wss://`.
pub const DEV_LOOPBACK_ENV: &str = "TERMINATOR_RELAY_DEV_LOOPBACK";
/// The only plain-WebSocket prefix [`dev_loopback`] accepts.
pub const DEV_LOOPBACK_PREFIX: &str = "ws://127.0.0.1:";

/// True only in a debug build with [`DEV_LOOPBACK_ENV`] set to `1`.
#[must_use]
pub fn dev_loopback() -> bool {
    #[cfg(debug_assertions)]
    {
        std::env::var_os(DEV_LOOPBACK_ENV).is_some_and(|v| v == "1")
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

/// `ws://127.0.0.1:PORT[/PATH]` with a valid port: the debug loopback form.
pub(crate) fn loopback_problem(url: &str) -> Option<&'static str> {
    let rest = url.strip_prefix(DEV_LOOPBACK_PREFIX)?;
    let (port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let valid = port.parse::<u16>().is_ok_and(|p| p > 0)
        && path.bytes().all(|b| b.is_ascii_graphic())
        && !path.contains(['?', '#', '@']);
    (!valid).then_some("Relay URL must be ws://127.0.0.1:PORT[/PATH]")
}

/// True only for the exact debug loopback form (no env check here).
pub(crate) fn valid_loopback_url(url: &str) -> bool {
    url.starts_with(DEV_LOOPBACK_PREFIX) && loopback_problem(url).is_none()
}

impl Options {
    /// Why these options cannot be saved, if they cannot.
    pub fn problem(&self) -> Option<&'static str> {
        if self.relay_url.starts_with(DEV_LOOPBACK_PREFIX) && dev_loopback() {
            return loopback_problem(&self.relay_url);
        }
        let Some(rest) = self.relay_url.strip_prefix("wss://") else {
            return Some("Relay URL must start with wss://");
        };
        let host = rest.split(['/', ':']).next().unwrap_or_default();
        let valid_host = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
        let valid_rest =
            rest.bytes().all(|b| b.is_ascii_graphic()) && !rest.contains(['?', '#', '@']);
        if self.relay_url.len() > MAX_URL || !valid_host || !valid_rest {
            return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
        }
        None
    }
}

/// GUI and CLI requests (`Request::RemoteRelay`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Control {
    /// Status, pairing state and paired devices.
    Status,
    /// Opens a pairing slot for 10 minutes; replaces an earlier one.
    Pair,
    /// Adds the device that shows `code` (the 6-digit code the desktop
    /// shows). Only an explicit click sends it.
    Approve { code: String },
    /// Closes the pairing slot and tells the phone.
    Cancel,
    /// Removes a device; its socket is closed at once.
    Revoke { id: String },
    /// Sets what a paired device may do (`remote-terminal-v1`).
    SetScope { id: String, scope: Scope },
    /// Ends the terminal and chat streams of one device, or of all.
    StopRemote { device: Option<String> },
}

/// The daemon's answer to every [`Control`] request.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reply {
    pub status: Status,
    /// Only in the answer to [`Control::Pair`]: the QR code text. It holds
    /// the pairing secret, so it is never saved or logged.
    #[serde(default)]
    pub pairing_url: Option<Secret>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub connection: Connection,
    /// The last connection error.
    pub error: Option<String>,
    pub pairing: Pairing,
    pub devices: Vec<Device>,
    /// Phone terminal and chat streams open now.
    #[serde(default)]
    pub attached: Vec<Attachment>,
    /// The newest audit lines, newest last.
    #[serde(default)]
    pub activity: Vec<AuditEntry>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Connection {
    #[default]
    Off,
    Connecting,
    Connected,
}

/// Pairing progress. `expires` is Unix seconds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pairing {
    #[default]
    Idle,
    /// The QR code is open; no phone yet.
    Waiting {
        expires: u64,
    },
    /// A phone proved the QR secret. The desktop asks the user to type the
    /// code the phone shows and approves only when it is `sas`.
    Confirm {
        name: String,
        sas: String,
        expires: u64,
    },
    Done {
        name: String,
    },
    Failed {
        reason: String,
    },
}

/// A paired iPhone. No key material.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created: u64,
    /// The app sent an APNs token.
    pub push: bool,
    /// Connected through the relay now.
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub scope: Scope,
    /// Unix seconds when Full control drops to View, when policy sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_expires: Option<u64>,
}

#[cfg(test)]
mod tests;
