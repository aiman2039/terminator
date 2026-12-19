//! Settings → Notifications → iPhone app (`remote-relay-v1`): the relay
//! connection, the pairing QR code, "Approve iPhone NAME? Code 123456" and
//! the paired devices. Hidden on daemons without the capability. Every
//! daemon call is a job off the GUI thread.
use crate::*;
use settings_controls::{FIELD_WIDTH, SettingsRowInput, settings_row};
use std::time::{Duration, Instant};
use terminator_core::remote_relay::{self, Connection, Control, Pairing, Reply, Secret, Status};

/// How often the open section asks the daemon for status.
const STATUS_EVERY: Duration = Duration::from_secs(2);

/// The daemon's last relay answers. GUI memory only; the pairing URL holds
/// the pairing secret and is never saved or logged.
#[derive(Default)]
pub(crate) struct RelayPairing {
    url: Option<Secret>,
    status: Option<Status>,
    asked: Option<Instant>,
    /// The 6-digit code the user typed from the iPhone during pairing.
    pub(crate) approve_code: String,
    /// The copied pairing link on the clipboard and its expiry, tracked so
    /// the link is cleared when pairing ends or expires.
    secret_clipboard: Option<(crate::clipboard::SecretClipboard, u64)>,
}

impl Drop for RelayPairing {
    fn drop(&mut self) {
        self.clear_secret_clipboard();
    }
}

impl RelayPairing {
    pub(crate) fn apply(&mut self, reply: Reply) {
        if reply.pairing_url.is_some() {
            self.clear_secret_clipboard();
            self.url = reply.pairing_url;
        }
        if !matches!(
            reply.status.pairing,
            Pairing::Waiting { .. } | Pairing::Confirm { .. }
        ) {
            self.url = None;
            self.clear_secret_clipboard();
        }
        if !matches!(reply.status.pairing, Pairing::Confirm { .. }) {
            self.approve_code.clear();
        }
        self.status = Some(reply.status);
    }

    fn due(&mut self) -> bool {
        let due = self.asked.is_none_or(|t| t.elapsed() >= STATUS_EVERY);
        if due {
            self.asked = Some(Instant::now());
        }
        due
    }

    fn track_secret_clipboard(&mut self, lease: crate::clipboard::SecretClipboard, expires: u64) {
        if let Some((old, _)) = self.secret_clipboard.replace((lease, expires)) {
            let _ = crate::clipboard::clear_secret_if_unchanged(old);
        }
    }

    fn clear_secret_clipboard(&mut self) {
        if let Some((lease, _)) = self.secret_clipboard.take() {
            let _ = crate::clipboard::clear_secret_if_unchanged(lease);
        }
    }

    fn expire_secret_clipboard(&mut self) {
        if self
            .secret_clipboard
            .is_some_and(|(_, expires)| terminator_core::now() >= expires)
        {
            self.clear_secret_clipboard();
        }
    }

    fn secret_clipboard_active(&self) -> bool {
        self.secret_clipboard.is_some()
    }
}

impl App {
    pub(super) fn iphone_app_supported(&self) -> bool {
        self.state
            .capabilities
            .iter()
            .any(|c| c == remote_relay::CAPABILITY)
    }

    pub(super) fn iphone_app_settings(&mut self, ui: &mut egui::Ui) {
        if self.phone_pairing.relay.due() {
            self.relay_control(Control::Status);
        }
        self.iphone_option_rows(ui);
        self.iphone_pairing_row(ui);
        self.iphone_devices_row(ui);
        let status = self.phone_pairing.relay.status.clone().unwrap_or_default();
        self.iphone_terminal_rows(ui, &status);
        ui.ctx().request_repaint_after(STATUS_EVERY);
    }

    fn relay_control(&self, control: Control) {
        let _ = self
            .jobs
            .send(Job::rpc(Request::RemoteRelay(control), After::None));
    }

    /// Keeps the copied pairing link safe while Settings is closed: clears
    /// it at expiry and asks the daemon for status so an earlier end clears
    /// it too.
    pub(crate) fn poll_relay_secret_clipboard(&mut self) {
        self.phone_pairing.relay.expire_secret_clipboard();
        if self.phone_pairing.relay.secret_clipboard_active() && self.phone_pairing.relay.due() {
            self.relay_control(Control::Status);
        }
    }

    fn iphone_option_rows(&mut self, ui: &mut egui::Ui) {
        let effective = terminator_core::policy::EffectivePolicy::cached();
        let relay_disabled = effective.policy.relay.disabled || effective.error.is_some();
        let text_disabled = effective.policy.disable_notice_text || effective.error.is_some();
        let url_locked = effective.policy.relay.managed_url.is_some() || effective.error.is_some();
        let options = &mut self.settings_draft.remote_relay;
        let status = self.phone_pairing.relay.status.clone().unwrap_or_default();
        settings_row(SettingsRowInput {
            ui,
            label: "iPhone app",
            description: "Keeps one encrypted connection to your relay. The relay sees no notice content. Replies are typed without Enter.",
            add_control: |ui| {
                let response = ui.add_enabled(
                    !relay_disabled,
                    egui::Checkbox::new(&mut options.enabled, "Connect to the relay"),
                );
                response.on_disabled_hover_text("Disabled by your organization");
                let text = match status.connection {
                    Connection::Off => "Off",
                    Connection::Connecting => "Connecting…",
                    Connection::Connected => "Connected",
                };
                ui.weak(text);
                if let Some(error) = &status.error {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
            },
        });
        settings_row(SettingsRowInput {
            ui,
            label: "Relay URL",
            description: "Your relay (wss:// only). Apply saves it.",
            add_control: |ui| {
                let field = ui.add_enabled(
                    !url_locked,
                    appearance::singleline(&mut options.relay_url)
                        .hint_text(remote_relay::DEFAULT_RELAY_URL)
                        .desired_width(FIELD_WIDTH),
                );
                field.on_disabled_hover_text("The relay URL is managed by your organization");
            },
        });
        settings_row(SettingsRowInput {
            ui,
            label: "Notice text on the iPhone",
            description: "The notice text can contain the agent's question and private prompt text. It is end-to-end encrypted.",
            add_control: |ui| {
                let response = ui.add_enabled(
                    !text_disabled,
                    egui::Checkbox::new(&mut options.include_text, "Show the notice text"),
                );
                response.on_disabled_hover_text("Disabled by your organization");
            },
        });
    }

    fn iphone_pairing_row(&mut self, ui: &mut egui::Ui) {
        let pairing = self
            .phone_pairing
            .relay
            .status
            .as_ref()
            .map(|s| s.pairing.clone())
            .unwrap_or_default();
        let url = self.phone_pairing.relay.url.clone();
        let effective = terminator_core::policy::EffectivePolicy::cached();
        let enabled = self.state.settings.remote_relay.enabled
            && effective
                .policy
                .relay_allowed(&self.state.settings.remote_relay.relay_url);
        let mut code = self.phone_pairing.relay.approve_code.clone();
        let mut action = None;
        settings_row(SettingsRowInput {
            ui,
            label: "Pair iPhone",
            description: "Scan the code with the Terminator iPhone app. Enter the code the iPhone shows to approve.",
            add_control: |ui| {
                action = pairing_controls(
                    ui,
                    &pairing,
                    PairingControls {
                        url: url.as_ref(),
                        enabled,
                        code: &mut code,
                    },
                );
            },
        });
        self.phone_pairing.relay.approve_code = code;
        if let Some(action) = action {
            match action {
                PairingAction::Control(control) => self.relay_control(control),
                PairingAction::CopyLink { text, expires } => {
                    #[cfg(target_os = "macos")]
                    if let Some(lease) = crate::clipboard::copy_secret(&text) {
                        self.phone_pairing
                            .relay
                            .track_secret_clipboard(lease, expires);
                    } else {
                        ui.ctx().copy_text(text);
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = expires;
                        ui.ctx().copy_text(text);
                    }
                }
            }
        }
    }

    fn iphone_devices_row(&mut self, ui: &mut egui::Ui) {
        let devices = self
            .phone_pairing
            .relay
            .status
            .as_ref()
            .map(|s| s.devices.clone())
            .unwrap_or_default();
        let mut revoke = None;
        settings_row(SettingsRowInput {
            ui,
            label: "Paired iPhones",
            description: "Revoke closes the device's connection at once.",
            add_control: |ui| {
                if devices.is_empty() {
                    ui.weak("No paired iPhones");
                }
                for device in &devices {
                    ui.horizontal(|ui| {
                        ui.label(&device.name);
                        if device.online {
                            ui.weak("online");
                        }
                        if !device.push {
                            ui.weak("no push");
                        }
                        if ui.button("Revoke").clicked() {
                            revoke = Some(device.id.clone());
                        }
                    });
                }
            },
        });
        if let Some(id) = revoke {
            self.relay_control(Control::Revoke { id });
            self.info = Some("iPhone revoked.".into());
        }
    }
}

struct PairingControls<'a> {
    url: Option<&'a Secret>,
    enabled: bool,
    code: &'a mut String,
}

/// A pairing button action returned to the dialog owner.
enum PairingAction {
    Control(Control),
    CopyLink { text: String, expires: u64 },
}

/// The pairing state and its buttons; returns the clicked action.
fn pairing_controls(
    ui: &mut egui::Ui,
    pairing: &Pairing,
    state: PairingControls<'_>,
) -> Option<PairingAction> {
    let PairingControls { url, enabled, code } = state;
    let mut action = None;
    let left = |expires: u64| expires.saturating_sub(now());
    match pairing {
        Pairing::Waiting { expires } if url.is_some() && left(*expires) > 0 => {
            let left = left(*expires);
            ui.weak(format!("Expires in {}:{:02}", left / 60, left % 60));
            if let Some(url) = url {
                super::phone::qr(ui, url.expose());
            }
            ui.horizontal(|ui| {
                if let Some(url) = url
                    && ui.button("Copy link").clicked()
                {
                    action = Some(PairingAction::CopyLink {
                        text: url.expose().to_owned(),
                        expires: *expires,
                    });
                }
                if ui.button("Cancel").clicked() {
                    action = Some(PairingAction::Control(Control::Cancel));
                }
            });
        }
        Pairing::Confirm { name, sas, .. } => {
            ui.label(egui::RichText::new(format!("Approve iPhone {name}?")).strong());
            ui.label("Enter the 6-digit code shown on the iPhone.");
            let response = ui.add(
                appearance::singleline(code)
                    .hint_text("123456")
                    .desired_width(100.0),
            );
            if response.changed() {
                code.retain(|c| c.is_ascii_digit());
                code.truncate(6);
            }
            let matches = code == sas;
            if !code.is_empty() && !matches {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "The code does not match the iPhone.",
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(matches, egui::Button::new("Approve"))
                    .clicked()
                {
                    action = Some(PairingAction::Control(Control::Approve {
                        code: sas.clone(),
                    }));
                }
                if ui.button("Cancel").clicked() {
                    action = Some(PairingAction::Control(Control::Cancel));
                }
            });
        }
        other => {
            match other {
                Pairing::Done { name } => {
                    ui.weak(format!("Paired {name}."));
                }
                Pairing::Failed { reason } => {
                    ui.colored_label(ui.visuals().warn_fg_color, reason);
                }
                _ => {}
            }
            let pair = ui.add_enabled(enabled, egui::Button::new("Pair iPhone"));
            if !enabled {
                pair.clone()
                    .on_disabled_hover_text("Turn on the iPhone app and Apply first");
            }
            if pair.clicked() {
                action = Some(PairingAction::Control(Control::Pair));
            }
        }
    }
    action
}
