//! The header indicator while a paired iPhone has a terminal or an agent
//! chat open (`remote-terminal-v1`): "iPhone attached (N)" with a menu of
//! the streams and Stop. Stop only queues work in the daemon.
use crate::*;
use terminator_core::remote_relay::{Attachment, Control};

impl App {
    pub(super) fn phone_attached_chip(&mut self, ui: &mut egui::Ui) {
        if self.state.phone_attachments.is_empty() {
            return;
        }
        let attached = self.state.phone_attachments.clone();
        let title = format!("iPhone attached ({})", attached.len());
        let shown = appearance::text_menu_button(ui, &title, |ui| phone_menu(ui, &attached));
        if let Some(Some(stop)) = shown.inner {
            let device = match stop {
                Stop::One(device) => Some(device),
                Stop::All => None,
            };
            let _ = self.jobs.send(Job::rpc(
                Request::RemoteRelay(Control::StopRemote { device }),
                After::None,
            ));
            self.info = Some("iPhone streams stopped.".into());
        }
    }

    /// The PHONE chip tip of a pane an iPhone shows; `None` when none does.
    pub(crate) fn phone_hover(&self, session: &str) -> Option<String> {
        let names: Vec<String> = self
            .state
            .phone_attachments
            .iter()
            .filter(|a| a.session == session)
            .map(|a| format!("{} ({})", a.name, a.mode))
            .collect();
        (!names.is_empty()).then(|| {
            format!(
                "Shown on iPhone: {}. Stop it from the iPhone attached menu in the header.",
                names.join(", ")
            )
        })
    }
}

/// A Stop click in the menu.
enum Stop {
    One(String),
    All,
}

/// The streams and the Stop items; returns the clicked Stop.
fn phone_menu(ui: &mut egui::Ui, attached: &[Attachment]) -> Option<Stop> {
    let mut stop = None;
    let mut devices: Vec<(&str, &str)> = Vec::new();
    for item in attached {
        ui.weak(format!("{} · {} · {}", item.name, item.mode, item.session));
        if !devices.iter().any(|(id, _)| *id == item.device) {
            devices.push((&item.device, &item.name));
        }
    }
    ui.separator();
    for (id, name) in devices {
        if appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: &format!("Stop {name}"),
            icon: "Smartphone",
            shortcut: "",
        })
        .clicked()
        {
            stop = Some(Stop::One(id.to_owned()));
        }
    }
    if appearance::menu_item(appearance::MenuItemInput {
        ui,
        label: "Stop all",
        icon: "Smartphone",
        shortcut: "",
    })
    .clicked()
    {
        stop = Some(Stop::All);
    }
    stop
}
