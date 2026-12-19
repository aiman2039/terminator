//! Settings → iPhone app, terminal access (`remote-terminal-v1`): the
//! computer switch, a scope per paired iPhone, the open streams with Stop
//! and the recent activity. Hidden on daemons without the capability.
//! Every daemon call is a job off the GUI thread.
use crate::*;
use settings_controls::{SettingsRowInput, settings_row};
use terminator_core::remote_relay::{Control, Scope, Status, terminal};

/// Activity lines shown, newest first.
const ACTIVITY_ROWS: usize = 12;

impl App {
    pub(super) fn iphone_terminal_supported(&self) -> bool {
        self.state
            .capabilities
            .iter()
            .any(|c| c == terminal::CAPABILITY)
    }

    pub(super) fn iphone_terminal_rows(&mut self, ui: &mut egui::Ui, status: &Status) {
        if !self.iphone_terminal_supported() {
            return;
        }
        let effective = terminator_core::policy::EffectivePolicy::cached();
        let terminal_disabled = effective.policy.disable_terminal || effective.error.is_some();
        let options = &mut self.settings_draft.remote_relay;
        settings_row(SettingsRowInput {
            ui,
            label: "Terminal access",
            description: "Lets paired iPhones see terminals, agent chats and read-only project review. Each iPhone also needs a scope below. Every terminal open asks for Face ID on the iPhone.",
            add_control: |ui| {
                let response = ui.add_enabled(
                    !terminal_disabled,
                    egui::Checkbox::new(&mut options.terminal, "Allow terminal access"),
                );
                response.on_disabled_hover_text("Disabled by your organization");
            },
        });
        let mut action = None;
        settings_row(SettingsRowInput {
            ui,
            label: "iPhone scopes",
            description: "Notices only is the default. View shows terminals, chats and project review read only. Full control adds keys, paste, new terminals and the chat composer.",
            add_control: |ui| action = scope_controls(ui, status, !terminal_disabled),
        });
        if !status.attached.is_empty() {
            settings_row(SettingsRowInput {
                ui,
                label: "Attached now",
                description: "Stop ends the iPhone's terminal and chat streams at once.",
                add_control: |ui| {
                    for item in &status.attached {
                        ui.weak(format!("{} · {} · {}", item.name, item.mode, item.session));
                    }
                    if ui.button("Stop all").clicked() {
                        action = Some(Control::StopRemote { device: None });
                    }
                },
            });
        }
        settings_row(SettingsRowInput {
            ui,
            label: "Activity",
            description: "Opens, closes, scope changes and refusals from relay-audit.log. Never typed or chat text.",
            add_control: |ui| activity(ui, status),
        });
        if let Some(control) = action {
            let _ = self
                .jobs
                .send(Job::rpc(Request::RemoteRelay(control), After::None));
        }
    }
}

fn scope_controls(ui: &mut egui::Ui, status: &Status, allow_terminal: bool) -> Option<Control> {
    let mut action = None;
    if status.devices.is_empty() {
        ui.weak("No paired iPhones");
    }
    for device in &status.devices {
        ui.horizontal(|ui| {
            ui.label(&device.name);
            let mut scope = if allow_terminal {
                device.scope
            } else {
                Scope::Notices
            };
            let response = ui.add_enabled_ui(allow_terminal, |ui| {
                egui::ComboBox::from_id_salt(("iphone-scope", &device.id))
                    .selected_text(scope.label())
                    .show_ui(ui, |ui| {
                        for choice in [Scope::Notices, Scope::View, Scope::Control] {
                            ui.selectable_value(&mut scope, choice, choice.label());
                        }
                    });
            });
            response
                .response
                .on_disabled_hover_text("Disabled by your organization");
            if allow_terminal
                && scope == Scope::Control
                && let Some(expires) = device.scope_expires
            {
                let left = expires.saturating_sub(now());
                ui.weak(format!("expires in {}:{:02}", left / 60, left % 60));
            }
            if scope != device.scope && allow_terminal {
                action = Some(Control::SetScope {
                    id: device.id.clone(),
                    scope,
                });
            }
        });
    }
    action
}

fn activity(ui: &mut egui::Ui, status: &Status) {
    if status.activity.is_empty() {
        ui.weak("Nothing yet");
        return;
    }
    let name = |id: &str| {
        status
            .devices
            .iter()
            .find(|d| d.id == id)
            .map_or_else(|| id.chars().take(6).collect(), |d| d.name.clone())
    };
    for entry in status.activity.iter().rev().take(ACTIVITY_ROWS) {
        let mut line = format!("{} {}", name(&entry.device), entry.event);
        for part in [&entry.session, &entry.detail] {
            if !part.is_empty() {
                line.push(' ');
                line.push_str(part);
            }
        }
        ui.weak(line);
    }
}
