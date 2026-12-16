//! Devices tool painting: device rows, the preview and explicit controls.
use super::DevicesTool;
use crate::*;
use terminator_core::devices::{self, Device, Input, Key, Platform};

const EMPTY: &str = "No running devices. Start an emulator, a simulator or connect a device \
yourself; Terminator never boots one.";

impl App {
    pub(crate) fn devices_panel(&mut self, ui: &mut egui::Ui) {
        self.devices.drawn = true;
        ui.strong("Devices");
        ui.add_space(4.0);
        if self.preferences.agent_device_control {
            ui.weak("Agents may use the device tools (Settings → Agents).");
        }
        let Some(listing) = self.devices.listing.clone() else {
            ui.weak("Looking for running devices…");
            return;
        };
        for hint in &listing.hints {
            ui.weak(hint);
        }
        if listing.devices.is_empty() {
            ui.weak(EMPTY);
            return;
        }
        let waiting = appearance::color(&self.theme.status_waiting);
        let text = appearance::color(&self.theme.text);
        for device in &listing.devices {
            device_row(ui, &mut self.devices, device, (text, waiting));
        }
        let Some(device) = self.devices.selected_device().cloned() else {
            return;
        };
        ui.separator();
        appearance::sidebar_scroll("devices-tool").show(ui, |ui| {
            device_controls(ui, &mut self.devices, &device);
            preview(ui, &mut self.devices, &device);
        });
    }
}

fn device_row(
    ui: &mut egui::Ui,
    tool: &mut DevicesTool,
    device: &Device,
    (text, waiting): (egui::Color32, egui::Color32),
) {
    let selected = tool.selected.as_deref() == Some(device.id.as_str());
    let platform = match device.platform {
        Platform::Android => "Android",
        Platform::Ios => "iOS",
    };
    let trailing = if device.ready() {
        platform.to_owned()
    } else {
        format!("{platform} · {}", device.state)
    };
    let row = appearance::row(appearance::RowInput {
        ui,
        label: &device.name,
        icon: "Smartphone",
        selected,
        height: 26.0,
        trailing: &trailing,
        tint: text,
    })
    .on_hover_text(&device.id);
    crate::shortcuts::tool_row_focus(ui, &row);
    if row.clicked() {
        tool.selected = Some(device.id.clone());
        tool.shot_error = None;
        tool.sent = None;
    }
    if tool.agent_controls(&device.id) {
        crate::flows::chip(ui, "agent controlled", waiting)
            .on_hover_text("An agent used a device tool on this device in the last minute");
    }
}

/// Back/Home/Recents and a text field (Android), or Open URL (iOS).
fn device_controls(ui: &mut egui::Ui, tool: &mut DevicesTool, device: &Device) {
    if !device.ready() {
        ui.weak(format!("{} is {}.", device.name, device.state));
        return;
    }
    match device.platform {
        Platform::Android => {
            ui.horizontal(|ui| {
                for (icon, tip, key) in [
                    ("ArrowLeft", "Back", Key::Back),
                    ("Circle", "Home", Key::Home),
                    ("Square", "Recent apps", Key::AppSwitch),
                ] {
                    if appearance::sidebar_action(ui, icon, tip).clicked() {
                        tool.send(Input::Key(key));
                    }
                }
            });
            let field = ui.add(
                appearance::singleline(&mut tool.text)
                    .char_limit(devices::MAX_TEXT)
                    .hint_text("Text to type on the device"),
            );
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (entered || ui.button("Type text").clicked()) && !tool.text.is_empty() {
                match devices::escape_text(&tool.text) {
                    Ok(_) => {
                        let text = std::mem::take(&mut tool.text);
                        tool.send(Input::Text(text));
                    }
                    Err(error) => tool.sent = Some(error.to_string()),
                }
            }
        }
        Platform::Ios => {
            ui.add(
                appearance::singleline(&mut tool.url).hint_text("URL to open, e.g. myapp://home"),
            );
            if ui.button("Open URL").clicked() && !tool.url.trim().is_empty() {
                tool.send(Input::OpenUrl(tool.url.trim().to_owned()));
            }
        }
    }
    if let Some(sent) = &tool.sent {
        ui.weak(sent);
    }
}

/// The screenshot, scaled to fit. A click on an Android screen is a tap.
fn preview(ui: &mut egui::Ui, tool: &mut DevicesTool, device: &Device) {
    if let Some(error) = &tool.shot_error {
        ui.weak(format!("No screenshot: {error}"));
    }
    let Some(shot) = tool.shot.as_ref().filter(|shot| shot.device == device.id) else {
        if device.ready() {
            ui.weak("Taking a screenshot…");
        }
        return;
    };
    let (width, height) = shot.size;
    if width == 0 || height == 0 {
        return;
    }
    let (w, h) = (width as f32, height as f32);
    let fit = (ui.available_width() / w).min(ui.available_height().max(240.0) / h);
    let shown = egui::vec2(w * fit, h * fit);
    let tappable = device.platform == Platform::Android && device.ready();
    let sense = if tappable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let image = egui::Image::new((shot.texture.id(), shown)).sense(sense);
    let response = ui.add(image);
    let response = if tappable {
        response.on_hover_text("Click to tap the device here")
    } else {
        response
    };
    if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        let rect = response.rect;
        let at = (pos.x - rect.min.x, pos.y - rect.min.y);
        if let Some((x, y)) = devices::map_point(at, (rect.width(), rect.height()), shot.size) {
            tool.send(Input::Tap(x, y));
        }
    }
}
