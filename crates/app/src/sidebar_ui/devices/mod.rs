//! Devices tool: running Android devices and emulators (`adb`) and booted
//! iOS simulators (`xcrun simctl`, macOS), with a screenshot preview of
//! the selected one. GUI memory only. Taps, text, keys and Open URL are
//! sent only on an explicit click. Nothing is booted, installed or stopped.
mod view;

use crate::devices_refresh::{DevicesJobs, DevicesUpdate, Request};
use crate::*;
use terminator_core::devices::{AgentUse, Device, Input, Listing};

/// The last screenshot of the selected device.
pub(crate) struct Shot {
    device: String,
    texture: egui::TextureHandle,
    /// Device pixels.
    size: (u32, u32),
}

/// GUI state of the Devices tool. The worker polls only while the tool is
/// drawn; a frame without it sends `None` and the polling stops.
pub(crate) struct DevicesTool {
    jobs: DevicesJobs,
    drawn: bool,
    generation: u64,
    request: Option<Request>,
    listing: Option<Listing>,
    agent: Option<AgentUse>,
    selected: Option<String>,
    shot: Option<Shot>,
    shot_error: Option<String>,
    text: String,
    url: String,
    /// Result of the last explicit input.
    sent: Option<String>,
}

impl DevicesTool {
    pub(crate) fn new(jobs: DevicesJobs) -> Self {
        Self {
            jobs,
            drawn: false,
            generation: 0,
            request: None,
            listing: None,
            agent: None,
            selected: None,
            shot: None,
            shot_error: None,
            text: String::new(),
            url: String::new(),
            sent: None,
        }
    }

    fn device(&self, id: &str) -> Option<&Device> {
        self.listing
            .as_ref()?
            .devices
            .iter()
            .find(|device| device.id == id)
    }

    /// The selected device, if it still runs.
    fn selected_device(&self) -> Option<&Device> {
        self.device(self.selected.as_deref()?)
    }

    /// The agent's call of the last minute on `device`, if any.
    fn agent_controls(&self, device: &str) -> bool {
        self.agent
            .as_ref()
            .is_some_and(|agent| agent.device == device)
    }

    /// Sends one explicit input to the selected device.
    fn send(&mut self, input: Input) {
        let Some(device) = self.selected_device().cloned() else {
            return;
        };
        self.sent = None;
        let _ = self.jobs.input.send((device, input));
    }
}

impl App {
    pub(crate) fn sync_devices_request(&mut self) {
        let tool = &mut self.devices;
        let drawn = std::mem::take(&mut tool.drawn);
        let next = drawn.then(|| tool.selected_device().filter(|d| d.ready()).cloned());
        if next
            == tool
                .request
                .as_ref()
                .map(|request| request.selected.clone())
        {
            return;
        }
        tool.generation = tool.generation.wrapping_add(1);
        tool.request = next.map(|selected| Request {
            selected,
            generation: tool.generation,
        });
        let _ = tool.jobs.watch.send(tool.request.clone());
    }

    pub(crate) fn handle_devices(&mut self, ctx: &egui::Context, update: DevicesUpdate) {
        let tool = &mut self.devices;
        match update {
            DevicesUpdate::Listed(listing, agent) => {
                tool.listing = Some(listing);
                tool.agent = agent;
            }
            DevicesUpdate::Shot(generation, device, shot) => {
                if generation != tool.generation || tool.selected.as_ref() != Some(&device) {
                    return;
                }
                match shot {
                    Ok(image) => {
                        tool.shot_error = None;
                        set_shot(ctx, &mut tool.shot, device, image);
                    }
                    Err(error) => tool.shot_error = Some(error),
                }
            }
            DevicesUpdate::Sent(name, Ok(())) => tool.sent = Some(format!("Sent to {name}.")),
            DevicesUpdate::Sent(name, Err(error)) => {
                tool.sent = Some(format!("Could not send to {name}: {error}"));
            }
        }
    }
}

/// Shows `image` as the screenshot of `device`, reusing the texture.
fn set_shot(ctx: &egui::Context, shot: &mut Option<Shot>, device: String, image: egui::ColorImage) {
    let size = image.resolution();
    let pixels = (
        u32::try_from(size[0]).unwrap_or(0),
        u32::try_from(size[1]).unwrap_or(0),
    );
    match shot {
        Some(shot) if shot.device == device => {
            shot.texture.set(image, egui::TextureOptions::LINEAR);
            shot.size = pixels;
        }
        _ => {
            let texture = ctx.load_texture("device-screen", image, egui::TextureOptions::LINEAR);
            *shot = Some(Shot {
                device,
                texture,
                size: pixels,
            });
        }
    }
}

#[cfg(test)]
mod tests;
