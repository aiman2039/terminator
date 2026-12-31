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
pub const UPDATE_CAPABILITY: &str = "relay-settings-v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Update {
    Enable(Option<String>),
    Disable,
    Terminal(bool),
}

impl Update {
    pub fn apply(self, options: &mut Options) {
        match self {
            Self::Enable(url) => {
                if let Some(url) = url {
                    options.relay_url = url;
                }
                options.enabled = true;
            }
            Self::Disable => options.enabled = false,
            Self::Terminal(value) => options.terminal = value,
        }
    }
}

#[test]
fn enabling_relay_preserves_a_previous_terminal_revocation() {
    let mut options = Options {
        terminal: true,
        include_text: true,
        ..Options::default()
    };
    let pending = Update::Enable(None);
    Update::Terminal(false).apply(&mut options);
    pending.apply(&mut options);
    assert!(options.enabled && !options.terminal && options.include_text);
}

/// The public relay used until the user types their own.
pub const DEFAULT_RELAY_URL: &str = "wss://terminator-relay.cyberdyne-systems.si";
/// Placeholder default saved by older builds; read as the public relay.
const LEGACY_DEFAULT_RELAY_URL: &str = "wss://relay.example.invalid";
const MAX_URL: usize = 512;

/// Settings of the iPhone app relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub enabled: bool,
    /// `wss://HOST[/base]`.
    #[serde(deserialize_with = "relay_url_from_settings")]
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

/// Reads a saved relay URL, moving the old placeholder default to the public
/// relay while keeping a user's own URL.
fn relay_url_from_settings<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let url = String::deserialize(deserializer)?;
    Ok(if url == LEGACY_DEFAULT_RELAY_URL {
        DEFAULT_RELAY_URL.to_owned()
    } else {
        url
    })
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
    if url.len() > MAX_URL {
        return Some("Relay URL is too long");
    }
    let rest = url.strip_prefix(DEV_LOOPBACK_PREFIX)?;
    let (port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let valid = port.parse::<u16>().is_ok_and(|p| p > 0)
        && path.bytes().all(|b| b.is_ascii_graphic())
        && !path.contains(['?', '#', '@', '\\'])
        && !path.split('/').any(|part| part == "..");
    (!valid).then_some("Relay URL must be ws://127.0.0.1:PORT[/PATH]")
}

/// True when `ip` is not a public unicast address the relay client must not
/// connect to outside the debug loopback: loopback, private, CGNAT,
/// link-local, multicast, documentation, unspecified, reserved and
/// IPv4-mapped ranges.
#[must_use]
pub fn blocked_resolved_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => blocked_ipv4(v4),
        std::net::IpAddr::V6(v6) => blocked_ipv6(v6),
    }
}

fn blocked_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_private()
        || v4.is_multicast()
        || v4.is_broadcast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 192 && o[1] == 0 && o[2] == 2)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        || o[0] >= 224
}

fn blocked_ipv6(v6: std::net::Ipv6Addr) -> bool {
    let s = v6.segments();
    if v6.is_unspecified() || v6.is_loopback() || v6.is_multicast() || v6.to_ipv4().is_some() {
        return true;
    }
    let first = s[0];
    (first & 0xe000) != 0x2000
        || (first & 0xffc0) == 0xfe80
        || (first & 0xffc0) == 0xfec0
        || (first & 0xfe00) == 0xfc00
        || (first == 0x2001 && s[1] == 0x0db8)
}

fn host_blocked(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(name) => {
            let lower = name.to_ascii_lowercase();
            let lower = lower.trim_end_matches('.');
            lower == "localhost" || lower.ends_with(".localhost")
        }
        url::Host::Ipv4(v4) => blocked_resolved_ip(std::net::IpAddr::V4(*v4)),
        url::Host::Ipv6(v6) => blocked_resolved_ip(std::net::IpAddr::V6(*v6)),
    }
}

/// True only for the exact debug loopback form (no env check here).
pub(crate) fn valid_loopback_url(url: &str) -> bool {
    url.starts_with(DEV_LOOPBACK_PREFIX) && loopback_problem(url).is_none()
}

/// Validates the wss:// URL part of relay options.
fn wss_problem(relay_url: &str, allow_local_host: bool) -> Option<&'static str> {
    if relay_url.len() > MAX_URL {
        return Some("Relay URL is too long");
    }
    let raw_path = relay_url
        .split_once("://")
        .and_then(|(_, rest)| rest.split_once('/').map(|(_, path)| path))
        .unwrap_or_default();
    if raw_path
        .split('/')
        .any(|part| part == ".." || part.eq_ignore_ascii_case("%2e%2e"))
    {
        return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
    }
    let Ok(url) = url::Url::parse(relay_url) else {
        return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
    };
    if url.scheme() != "wss" {
        return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
    }
    let Some(host) = url.host() else {
        return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
    };
    if !allow_local_host && host_blocked(&host) {
        return Some("Relay URL must use a public host");
    }
    if url
        .path()
        .split('/')
        .any(|part| part == ".." || part.eq_ignore_ascii_case("%2e%2e"))
        || !relay_url.bytes().all(|b| b.is_ascii_graphic())
        || relay_url.contains('\\')
    {
        return Some("Relay URL must be wss://HOST[:PORT][/PATH]");
    }
    None
}

/// Managed policy rules may name loopback hosts so they can match the exact
/// debug loopback form. The dialer still refuses a non-public connection.
pub(crate) fn policy_relay_url_problem(relay_url: &str) -> Option<&'static str> {
    wss_problem(relay_url, true)
}

impl Options {
    /// Why these options cannot be saved, if they cannot.
    pub fn problem(&self) -> Option<&'static str> {
        if self.relay_url.starts_with(DEV_LOOPBACK_PREFIX) && dev_loopback() {
            return loopback_problem(&self.relay_url);
        }
        wss_problem(&self.relay_url, false)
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
    /// 6-digit code the phone shows; `Control::Approve` checks it in the
    /// daemon and never exposes the code in status.
    Confirm {
        name: String,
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
