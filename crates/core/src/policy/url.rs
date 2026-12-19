//! Canonical relay URL and host rules shared by policy and validation.
use super::RelayOptions;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RelayKey {
    scheme: String,
    pub(super) host: String,
    port: u16,
    path: String,
}

impl RelayKey {
    pub(super) fn canonical(&self) -> String {
        format!("{}://{}:{}{}", self.scheme, self.host, self.port, self.path)
    }
}

pub(super) fn relay_key(url: &str) -> Option<RelayKey> {
    relay_key_with_loopback(url, false)
}

/// Exact debug loopback `ws://127.0.0.1:PORT[/PATH]` key. The caller checks
/// `dev_loopback()` and policy rules.
pub(super) fn loopback_relay_key(url: &str) -> Option<RelayKey> {
    relay_key_with_loopback(url, true).filter(|key| key.scheme == "ws")
}

fn relay_key_with_loopback(url: &str, allow_loopback: bool) -> Option<RelayKey> {
    let parsed = url::Url::parse(url).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    let is_loopback =
        scheme == "ws" && allow_loopback && crate::remote_relay::valid_loopback_url(url);
    if scheme != "wss" && !is_loopback {
        return None;
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let host = canonical_host(parsed.host_str()?)?;
    if !valid_host(&host) || (is_loopback && host != "127.0.0.1") {
        return None;
    }
    let port = if is_loopback {
        parsed.port()?
    } else {
        parsed.port_or_known_default()?
    };
    if port == 0 {
        return None;
    }
    let path = parsed.path().trim_end_matches('/').to_owned();
    if path.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    Some(RelayKey {
        scheme,
        host,
        port,
        path,
    })
}

/// Would a policy rule for `other` refer to `self` after ignoring the
/// diagnostic loopback scheme difference?
pub(super) fn same_host_port_path(a: &RelayKey, b: &RelayKey) -> bool {
    a.host == b.host && a.port == b.port && a.path == b.path
}

pub(super) fn canonical_url(url: &str) -> Option<String> {
    relay_key(url).map(|key| key.canonical())
}

pub(super) fn canonical_host(host: &str) -> Option<String> {
    let trimmed = host.trim_end_matches('.');
    (!trimmed.is_empty()).then(|| trimmed.to_ascii_lowercase())
}

pub(super) fn same_relay_url(a: &str, b: &str) -> bool {
    let (Some(left), Some(right)) = (relay_key(a), relay_key(b)) else {
        return false;
    };
    left == right
}

pub(super) fn valid_relay_url(url: &str) -> bool {
    url.starts_with("wss://")
        && relay_key(url).is_some()
        && RelayOptions {
            enabled: true,
            relay_url: url.to_owned(),
            ..RelayOptions::default()
        }
        .problem()
        .is_none()
}

pub(super) fn valid_host(host: &str) -> bool {
    let Some(host) = canonical_host(host) else {
        return false;
    };
    (1..=253).contains(&host.len())
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

pub(super) fn valid_proxy(proxy: &str) -> bool {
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
