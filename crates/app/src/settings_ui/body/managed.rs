//! Settings banner for a managed enterprise policy (`managed-policy-v1`).
use crate::*;
use terminator_core::policy::{DialerMode, EffectivePolicy};

impl App {
    pub(crate) fn managed_policy_banner(&mut self, ui: &mut egui::Ui) {
        let effective = EffectivePolicy::load();
        if !effective.managed() {
            return;
        }
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.strong("Managed by your organization");
            if let Some(error) = &effective.error {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Managed policy is invalid and fails closed: {error}"),
                );
            }
            for line in effective_lines(&effective) {
                ui.weak(line);
            }
        });
        ui.add_space(8.0);
    }
}

fn effective_lines(effective: &EffectivePolicy) -> Vec<String> {
    let policy = &effective.policy;
    let mut lines = Vec::new();
    let relay = &policy.relay;
    if relay.disabled {
        lines.push("Relay: disabled".into());
    } else if let Some(url) = &relay.managed_url {
        lines.push(format!("Relay: managed URL {url}"));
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
    if policy.disable_notice_text {
        lines.push("Notice text in apps and pushes: disabled".into());
    }
    match policy.dialer.mode {
        DialerMode::Os => {}
        DialerMode::Proxy => lines.push("Relay dialer: HTTP CONNECT proxy".into()),
        DialerMode::Command => lines.push("Relay dialer: command".into()),
    }
    if let Some(path) = &effective.source {
        lines.push(format!("Policy file: {}", path.display()));
    }
    lines
}
