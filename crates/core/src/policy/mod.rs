//! Managed enterprise policy (`managed-policy-v1`).
//!
//! Unmanaged installs have no policy file and keep the shipping defaults.
//! An administrator places one strict TOML file at the platform path (or
//! points `TERMINATOR_POLICY_FILE` at it). Unknown keys, a bad value or an
//! unreadable explicit file fail closed: remote features are off and the
//! error is visible in Settings.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::Settings;
use crate::remote_relay::Options as RelayOptions;
use crate::remote_reply::Options as ReplyOptions;

/// The daemon and GUI honor managed policy and advertise it.
pub const CAPABILITY: &str = "managed-policy-v1";
/// Environment variable that names an explicit policy file. A set variable
/// with a missing or bad file fails closed.
pub const ENV_POLICY_FILE: &str = "TERMINATOR_POLICY_FILE";
const POLICY_VERSION: u32 = 1;
const MAX_TIMEOUT_SECS: u32 = 120;
const DEFAULT_TIMEOUT_SECS: u32 = 10;

/// Why a policy file or value was rejected.
#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("Unsupported managed policy version {version}; expected 1")]
    Version { version: u32 },
    #[error("Managed policy TOML is invalid")]
    Toml(#[from] toml_edit::de::Error),
    #[error("Managed policy file is not valid UTF-8")]
    Utf8,
    #[error("Managed policy file cannot be read")]
    Read,
    #[error("relay.require_managed needs relay.managed_url")]
    RequireManagedWithoutUrl,
    #[error("Managed policy relay URL is not a valid wss:// URL")]
    InvalidRelayUrl,
    #[error("Managed policy host list entries must be DNS names")]
    InvalidHost,
    #[error("relay.managed_url is refused by the relay rules")]
    ManagedUrlRefused,
    #[error("Dialer proxy must be http://HOST:PORT with no credentials, path or query")]
    InvalidProxy,
    #[error("Dialer command must be an absolute path without control characters")]
    InvalidDialerCommand,
    #[error("Dialer timeout must be 0–120 seconds (0 means the default 10 seconds)")]
    InvalidTimeout,
    #[error("terminal_control_minutes must be 0–1440 (0 means no expiry)")]
    InvalidControlExpiry,
}

/// The full managed policy. `deny_unknown_fields` makes a typo fail closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Policy {
    #[serde(default = "policy_version")]
    pub version: u32,
    pub relay: RelayPolicy,
    /// Disable the loopback phone page (`remote-reply-v1`).
    pub disable_phone_page: bool,
    /// Disable iPhone terminal and chat access (`remote-terminal-v1`).
    pub disable_terminal: bool,
    /// Remove notice text from the app, pushes and the phone page.
    pub disable_notice_text: bool,
    /// Corporate proxy or command dialer for the daemon relay socket.
    pub dialer: DialerPolicy,
    /// Minutes until Full control drops to View; 0 keeps it until changed.
    pub terminal_control_minutes: u32,
}

fn policy_version() -> u32 {
    POLICY_VERSION
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            version: POLICY_VERSION,
            relay: RelayPolicy::default(),
            disable_phone_page: false,
            disable_terminal: false,
            disable_notice_text: false,
            dialer: DialerPolicy::default(),
            terminal_control_minutes: 0,
        }
    }
}

/// Relay URL rules. A managed relay URL pins the setting; allow lists
/// restrict what a user may select when no managed URL is pinned.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RelayPolicy {
    /// Turn the relay connection off.
    pub disabled: bool,
    /// Require the pinned `managed_url`.
    pub require_managed: bool,
    pub managed_url: Option<String>,
    pub allow_urls: Vec<String>,
    pub allow_hosts: Vec<String>,
    pub deny_urls: Vec<String>,
    pub deny_hosts: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialerMode {
    #[default]
    Os,
    Proxy,
    Command,
}

/// Optional relay dialer override. The default is the OS TCP dialer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DialerPolicy {
    pub mode: DialerMode,
    /// `http://HOST:PORT` for an HTTP CONNECT proxy. No credentials.
    pub proxy: String,
    /// Absolute path of a command dialer. It gets `HOST PORT` as argv and
    /// bridges stdin/stdout to the relay. No secrets go in argv.
    pub command: String,
    /// Connect timeout in seconds; 0 uses the default of 10.
    pub timeout_seconds: u32,
}

impl DialerPolicy {
    #[must_use]
    pub fn timeout(&self) -> std::time::Duration {
        let secs = if self.timeout_seconds == 0 {
            DEFAULT_TIMEOUT_SECS
        } else {
            self.timeout_seconds
        };
        std::time::Duration::from_secs(u64::from(secs))
    }
}

impl Policy {
    /// Parses one strict TOML policy document and validates it.
    pub fn parse(text: &str) -> Result<Self, PolicyError> {
        let policy: Self = toml_edit::de::from_str(text)?;
        policy.validate()?;
        Ok(policy)
    }

    /// Validates every value that could weaken a guarantee or fail at use.
    pub fn validate(&self) -> Result<(), PolicyError> {
        if self.version != POLICY_VERSION {
            return Err(PolicyError::Version {
                version: self.version,
            });
        }
        if self.relay.require_managed && self.relay.managed_url.is_none() {
            return Err(PolicyError::RequireManagedWithoutUrl);
        }
        for url in self
            .relay
            .managed_url
            .iter()
            .chain(&self.relay.allow_urls)
            .chain(&self.relay.deny_urls)
        {
            if !valid_relay_url(url) {
                return Err(PolicyError::InvalidRelayUrl);
            }
        }
        for host in self.relay.allow_hosts.iter().chain(&self.relay.deny_hosts) {
            if !valid_host(host) {
                return Err(PolicyError::InvalidHost);
            }
        }
        if let Some(managed) = &self.relay.managed_url
            && !self.relay_allowed(managed)
        {
            return Err(PolicyError::ManagedUrlRefused);
        }
        if self.dialer.timeout_seconds > MAX_TIMEOUT_SECS {
            return Err(PolicyError::InvalidTimeout);
        }
        if self.terminal_control_minutes > 1440 {
            return Err(PolicyError::InvalidControlExpiry);
        }
        match self.dialer.mode {
            DialerMode::Os => {}
            DialerMode::Proxy => {
                if !valid_proxy(&self.dialer.proxy) {
                    return Err(PolicyError::InvalidProxy);
                }
            }
            DialerMode::Command => {
                let command = &self.dialer.command;
                if !std::path::Path::new(command).is_absolute()
                    || command.len() > 1024
                    || command.chars().any(|c| c.is_control() || c == '\0')
                {
                    return Err(PolicyError::InvalidDialerCommand);
                }
            }
        }
        Ok(())
    }

    /// True when `url` is a relay URL this policy allows.
    #[must_use]
    pub fn relay_allowed(&self, url: &str) -> bool {
        if self.relay.disabled {
            return false;
        }
        if let Some(managed) = &self.relay.managed_url
            && url != managed
        {
            return false;
        }
        let host = host_of(url).unwrap_or_default();
        if self.relay.deny_urls.iter().any(|u| u == url)
            || self
                .relay
                .deny_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(host))
        {
            return false;
        }
        let allow_listed = !self.relay.allow_urls.is_empty() || !self.relay.allow_hosts.is_empty();
        if !allow_listed {
            return true;
        }
        self.relay.allow_urls.iter().any(|u| u == url)
            || self
                .relay
                .allow_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(host))
    }

    /// The relay URL after policy: the managed URL when set, else `current`.
    #[must_use]
    pub fn relay_url(&self, current: &str) -> String {
        self.relay
            .managed_url
            .clone()
            .unwrap_or_else(|| current.to_owned())
    }

    /// Applies the policy to relay options. Forced-off fields stay off.
    pub fn apply_to_relay_options(&self, options: &mut RelayOptions) {
        options.relay_url = self.relay_url(&options.relay_url);
        if self.relay.disabled || !self.relay_allowed(&options.relay_url) {
            options.enabled = false;
        }
        if self.disable_terminal {
            options.terminal = false;
        }
        if self.disable_notice_text {
            options.include_text = false;
        }
    }

    /// Applies the policy to phone page options. Forced-off fields stay off.
    pub fn apply_to_reply_options(&self, options: &mut ReplyOptions) {
        if self.disable_phone_page {
            options.enabled = false;
        }
        if self.disable_notice_text {
            options.include_text = false;
        }
    }

    /// Applies the policy to full settings. No unmanaged value changes.
    pub fn apply_to_settings(&self, settings: &mut Settings) {
        self.apply_to_relay_options(&mut settings.remote_relay);
        self.apply_to_reply_options(&mut settings.remote_reply);
        if self.disable_notice_text {
            settings.ntfy_options.include_text = false;
        }
    }

    /// Why a user edit is refused by policy, if it is.
    #[must_use]
    pub fn forbidden_change(&self, current: &Settings, proposed: &Settings) -> Option<String> {
        let relay = &proposed.remote_relay;
        if self.relay.disabled && relay.enabled {
            return Some("The relay is disabled by your organization.".into());
        }
        let managed_url = &self.relay.managed_url;
        if let Some(managed) = managed_url
            && relay.relay_url != *managed
        {
            return Some("The relay URL is managed by your organization.".into());
        }
        if relay.relay_url != current.remote_relay.relay_url
            && !self.relay_allowed(&relay.relay_url)
        {
            return Some("This relay URL is not allowed by your organization.".into());
        }
        if relay.enabled && !self.relay_allowed(&relay.relay_url) {
            return Some("This relay URL is not allowed by your organization.".into());
        }
        if self.disable_terminal && relay.terminal {
            return Some("Terminal access is disabled by your organization.".into());
        }
        if self.disable_phone_page && proposed.remote_reply.enabled {
            return Some("The phone page is disabled by your organization.".into());
        }
        if self.disable_notice_text
            && (relay.include_text
                || proposed.remote_reply.include_text
                || proposed.ntfy_options.include_text)
        {
            return Some("Notice text is disabled by your organization.".into());
        }
        None
    }

    /// A fail-closed policy used when a policy file is invalid.
    #[must_use]
    pub fn restrictive() -> Self {
        Self {
            version: POLICY_VERSION,
            relay: RelayPolicy {
                disabled: true,
                require_managed: false,
                managed_url: None,
                allow_urls: Vec::new(),
                allow_hosts: Vec::new(),
                deny_urls: Vec::new(),
                deny_hosts: Vec::new(),
            },
            disable_phone_page: true,
            disable_terminal: true,
            disable_notice_text: true,
            dialer: DialerPolicy::default(),
            terminal_control_minutes: 0,
        }
    }
}

/// The loaded policy plus where it came from and any failure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectivePolicy {
    pub policy: Policy,
    pub source: Option<PathBuf>,
    pub error: Option<String>,
}

impl EffectivePolicy {
    /// True when a managed source applies (including an invalid one).
    #[must_use]
    pub fn managed(&self) -> bool {
        self.source.is_some() || self.error.is_some()
    }

    /// Loads the platform policy file, or `TERMINATOR_POLICY_FILE` when set.
    #[must_use]
    pub fn load() -> Self {
        if let Some(explicit) = std::env::var_os(ENV_POLICY_FILE) {
            let path = PathBuf::from(explicit);
            return Self::load_explicit(&path);
        }
        let path = platform_policy_path();
        Self::load_optional(&path)
    }

    /// Loads a named file; a missing or invalid file fails closed.
    #[must_use]
    pub fn load_explicit(path: &Path) -> Self {
        match Self::read(path) {
            Ok(policy) => Self {
                policy,
                source: Some(path.to_path_buf()),
                error: None,
            },
            Err(error) => Self {
                policy: Policy::restrictive(),
                source: Some(path.to_path_buf()),
                error: Some(error.to_string()),
            },
        }
    }

    /// Loads an optional file; a missing file means unmanaged defaults.
    /// Any other read error (for example permissions) fails closed.
    #[must_use]
    pub fn load_optional(path: &Path) -> Self {
        match std::fs::metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            _ => Self::load_explicit(path),
        }
    }

    fn read(path: &Path) -> Result<Policy, PolicyError> {
        let bytes = std::fs::read(path).map_err(|_| PolicyError::Read)?;
        let text = String::from_utf8(bytes).map_err(|_| PolicyError::Utf8)?;
        Policy::parse(&text)
    }
}

/// The platform path of the managed policy file.
#[must_use]
pub fn platform_policy_path() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/Terminator/policy.toml")
    } else if cfg!(target_os = "windows") {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("Terminator")
            .join("policy.toml")
    } else {
        PathBuf::from("/etc/terminator/policy.toml")
    }
}

fn valid_relay_url(url: &str) -> bool {
    RelayOptions {
        enabled: true,
        relay_url: url.to_owned(),
        ..RelayOptions::default()
    }
    .problem()
    .is_none()
}

fn valid_host(host: &str) -> bool {
    (1..=253).contains(&host.len())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn valid_proxy(proxy: &str) -> bool {
    let Ok(url) = url::Url::parse(proxy) else {
        return false;
    };
    url.scheme() == "http"
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some()
        && url.port().is_some()
        && (url.path() == "/" || url.path().is_empty())
        && url.query().is_none()
        && url.fragment().is_none()
}

fn host_of(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("wss://")
        .or_else(|| url.strip_prefix("ws://"))?;
    let authority = rest.split('/').next()?;
    Some(authority.split(':').next().unwrap_or(authority))
}

#[cfg(test)]
mod tests;
