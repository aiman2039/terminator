//! Plain effective-policy lines shown in Settings and documentation.
use super::{DialerMode, EffectivePolicy};

impl EffectivePolicy {
    /// Plain lines that show the effective policy in Settings and docs.
    #[must_use]
    pub fn summary_lines(&self) -> Vec<String> {
        let policy = &self.policy;
        let mut lines = Vec::new();
        let relay = &policy.relay;
        if relay.disabled {
            lines.push("Relay: disabled".into());
        } else {
            if let Some(url) = &relay.managed_url {
                lines.push(format!("Relay: managed URL {url}"));
            }
            if relay.require_managed {
                lines.push("Relay: managed URL required".into());
            }
        }
        if !relay.allow_hosts.is_empty() {
            lines.push(format!(
                "Allowed relay hosts: {}",
                relay.allow_hosts.join(", ")
            ));
        }
        if !relay.allow_urls.is_empty() {
            lines.push(format!(
                "Allowed relay URLs: {}",
                relay.allow_urls.join(", ")
            ));
        }
        if !relay.deny_hosts.is_empty() {
            lines.push(format!(
                "Denied relay hosts: {}",
                relay.deny_hosts.join(", ")
            ));
        }
        if !relay.deny_urls.is_empty() {
            lines.push(format!("Denied relay URLs: {}", relay.deny_urls.join(", ")));
        }
        if policy.disable_phone_page {
            lines.push("Phone page: disabled".into());
        }
        if policy.disable_terminal {
            lines.push("iPhone terminal access: disabled".into());
        }
        if policy.terminal_control_minutes > 0 {
            lines.push(format!(
                "Full control expires after {} minutes",
                policy.terminal_control_minutes
            ));
        }
        if policy.disable_notice_text {
            lines.push("Notice text in apps and pushes: disabled".into());
        }
        match policy.dialer.mode {
            DialerMode::Os => lines.push(format!(
                "Relay dialer: OS default ({} s timeout)",
                policy.dialer.timeout().as_secs()
            )),
            DialerMode::Proxy => lines.push(format!(
                "Relay dialer: HTTP CONNECT proxy {} ({} s timeout)",
                policy.dialer.proxy,
                policy.dialer.timeout().as_secs()
            )),
            DialerMode::Command => lines.push(format!(
                "Relay dialer: command {} ({} s timeout)",
                policy.dialer.command,
                policy.dialer.timeout().as_secs()
            )),
        }
        if let Some(path) = &self.source {
            lines.push(format!("Policy file: {}", path.display()));
        }
        lines
    }
}
