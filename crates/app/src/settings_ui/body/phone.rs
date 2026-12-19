//! Settings → Notifications → Phone page (`remote-reply-v1`): the opt-in
//! loopback page for approve and reply from a phone, its pairing code (text
//! and QR) and the paired devices. Hidden on daemons without the capability.
use crate::*;
use settings_controls::{FIELD_WIDTH, SettingsRowInput, settings_row};
use std::time::{Duration, Instant};
use terminator_core::remote_reply::{self, Control, Reply, Secret, Status};

/// How often the open section asks the daemon for devices and status.
const STATUS_EVERY: Duration = Duration::from_secs(3);

/// The daemon's last pairing answers. GUI memory only; the code is a
/// redacted [`Secret`] and is never saved or logged.
#[derive(Default)]
pub(crate) struct PhonePairing {
    code: Option<(Secret, u64)>,
    status: Option<Status>,
    asked: Option<Instant>,
    /// iPhone app relay status (`remote-relay-v1`).
    pub(crate) relay: super::iphone::RelayPairing,
}

impl PhonePairing {
    pub(crate) fn apply(&mut self, reply: Reply) {
        match reply {
            Reply::Pairing { code, expires } => self.code = Some((code, expires)),
            Reply::Status(status) => self.status = Some(status),
        }
    }

    fn due(&mut self) -> bool {
        let due = self.asked.is_none_or(|t| t.elapsed() >= STATUS_EVERY);
        if due {
            self.asked = Some(Instant::now());
        }
        due
    }
}

impl App {
    pub(super) fn phone_page_supported(&self) -> bool {
        self.state
            .capabilities
            .iter()
            .any(|c| c == remote_reply::CAPABILITY)
    }

    pub(super) fn phone_page_settings(&mut self, ui: &mut egui::Ui) {
        if self.phone_pairing.due() {
            self.phone_control(Control::Devices);
        }
        self.phone_page_rows(ui);
        self.phone_pairing_row(ui);
        self.phone_devices_row(ui);
    }

    fn phone_control(&self, control: Control) {
        let _ = self
            .jobs
            .send(Job::rpc(Request::RemoteReply(control), After::None));
    }

    fn phone_page_rows(&mut self, ui: &mut egui::Ui) {
        let effective = terminator_core::policy::EffectivePolicy::cached();
        let page_disabled = effective.policy.disable_phone_page || effective.error.is_some();
        let text_disabled = effective.policy.disable_notice_text || effective.error.is_some();
        let options = &mut self.settings_draft.remote_reply;
        let status = self.phone_pairing.status.clone().unwrap_or_default();
        settings_row(SettingsRowInput {
            ui,
            label: "Phone page",
            description: "Serves a page on 127.0.0.1 only. Reach it through your own tunnel (Tailscale, ssh -L, Cloudflare Tunnel). Replies are typed without Enter.",
            add_control: |ui| {
                let response = ui.add_enabled(
                    !page_disabled,
                    egui::Checkbox::new(&mut options.enabled, "Serve the phone page"),
                );
                response.on_disabled_hover_text("Disabled by your organization");
                match (&status.listening, &status.error) {
                    (Some(address), _) => {
                        ui.weak(format!("Listening on http://{address}"));
                    }
                    (None, Some(error)) => {
                        ui.colored_label(ui.visuals().warn_fg_color, error);
                    }
                    (None, None) => {}
                }
            },
        });
        settings_row(SettingsRowInput {
            ui,
            label: "Port",
            description: "Loopback port, 1024–65535.",
            add_control: |ui| {
                ui.add(egui::DragValue::new(&mut options.port).range(1024..=65535));
            },
        });
        hosts_row(ui, &mut options.hosts);
        settings_row(SettingsRowInput {
            ui,
            label: "Notice text on the phone",
            description: "The notice text can contain the agent's question and private prompt text.",
            add_control: |ui| {
                let response = ui.add_enabled(
                    !text_disabled,
                    egui::Checkbox::new(&mut options.include_text, "Show the notice text"),
                );
                response.on_disabled_hover_text("Disabled by your organization");
            },
        });
    }

    fn phone_pairing_row(&mut self, ui: &mut egui::Ui) {
        let mut pair = false;
        let code = self.phone_pairing.code.clone();
        let effective = terminator_core::policy::EffectivePolicy::cached();
        let allowed = !effective.policy.disable_phone_page && effective.error.is_none();
        settings_row(SettingsRowInput {
            ui,
            label: "Pair a phone",
            description: "Open the page on the phone and type this code. It works once, for 5 minutes.",
            add_control: |ui| {
                let response = ui.add_enabled(allowed, egui::Button::new("New pairing code"));
                pair = response.clicked();
                response.on_disabled_hover_text("Disabled by your organization");
                let left = code
                    .as_ref()
                    .map_or(0, |(_, expires)| expires.saturating_sub(now()));
                if let Some((code, _)) = code.filter(|_| left > 0) {
                    ui.label(egui::RichText::new(code.expose()).monospace().strong());
                    ui.weak(format!("Expires in {}:{:02}", left / 60, left % 60));
                    qr(ui, code.expose());
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
            },
        });
        if pair {
            self.phone_control(Control::Pair);
        }
    }

    fn phone_devices_row(&mut self, ui: &mut egui::Ui) {
        let devices = self
            .phone_pairing
            .status
            .as_ref()
            .map(|s| s.devices.clone())
            .unwrap_or_default();
        let mut revoke = None;
        settings_row(SettingsRowInput {
            ui,
            label: "Paired devices",
            description: "Revoke stops a device's token at once.",
            add_control: |ui| {
                if devices.is_empty() {
                    ui.weak("No paired devices");
                }
                for device in &devices {
                    ui.horizontal(|ui| {
                        ui.label(&device.name);
                        if device.last_seen.is_some() {
                            ui.weak("seen");
                        }
                        if ui.button("Revoke").clicked() {
                            revoke = Some(device.id.clone());
                        }
                    });
                }
            },
        });
        if let Some(id) = revoke {
            self.phone_control(Control::Revoke { id });
            self.info = Some("Phone revoked.".into());
        }
    }
}

/// Tunnel host names as one comma-separated field. The typed text stays as
/// a draft so a trailing comma is not lost while typing.
fn hosts_row(ui: &mut egui::Ui, hosts: &mut Vec<String>) {
    let id = egui::Id::unique("phone-page-hosts-draft");
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| hosts.join(", "));
    settings_row(SettingsRowInput {
        ui,
        label: "Tunnel host names",
        description: "Host names your tunnel sends, besides 127.0.0.1 and localhost. Other Host headers are refused.",
        add_control: |ui| {
            let field = ui.add(
                appearance::singleline(&mut text)
                    .hint_text("laptop.tailnet.ts.net")
                    .desired_width(FIELD_WIDTH),
            );
            if field.changed() {
                *hosts = text
                    .split([',', ' '])
                    .map(str::trim)
                    .filter(|h| !h.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
        },
    });
    ui.data_mut(|data| data.insert_temp(id, text));
}

/// The pairing code as a QR code (`qrcode`), painted as squares.
/// The quiet zone is the required 4 modules and each module is a whole
/// number of device pixels so phones can resolve the code.
pub(super) fn qr(ui: &mut egui::Ui, text: &str) {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return;
    };
    let width = code.width();
    const QUIET: usize = 4;
    let cells = width.saturating_add(2 * QUIET);
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    let avail = ui.available_width();
    let max_side = if avail > 180.0 {
        avail.min(420.0)
    } else {
        180.0
    };
    let cell_px = ((max_side * ppp) / cells as f32).floor().max(1.0);
    let cell = cell_px / ppp;
    let side = cell * cells as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let origin = egui::pos2(
        (rect.min.x * ppp).round() / ppp,
        (rect.min.y * ppp).round() / ppp,
    );
    let area = egui::Rect::from_min_size(origin, egui::vec2(side, side));
    painter.rect_filled(area, egui::CornerRadius::ZERO, egui::Color32::WHITE);
    let inset = cell * QUIET as f32;
    for (y, row) in code.to_colors().chunks(width.max(1)).enumerate() {
        for (x, color) in row.iter().enumerate() {
            if *color != qrcode::Color::Dark {
                continue;
            }
            let min = egui::pos2(
                origin.x + inset + cell * x as f32,
                origin.y + inset + cell * y as f32,
            );
            painter.rect_filled(
                egui::Rect::from_min_size(min, egui::vec2(cell, cell)),
                egui::CornerRadius::ZERO,
                egui::Color32::BLACK,
            );
        }
    }
}
