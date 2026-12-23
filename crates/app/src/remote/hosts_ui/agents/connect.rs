//! Opening an agent terminal: the transport choice, and the checked SSH
//! connection that shows the error of OpenSSH or of its proxy as it is.
use super::worker;
use crate::appearance;
use eframe::egui;
use std::time::Duration;
use terminator_core::{
    CommandOptions, Paths, Request, Response,
    remote::{
        RemoteProject,
        agent::{CreateRequest, Transport, connect_error},
    },
    rpc, run_command, ssh,
};

/// The transport that the user clicked. Mosh comes first only on a host
/// that uses it for its terminals.
pub(super) fn connect_buttons(
    ui: &mut egui::Ui,
    host: &RemoteProject,
    ssh_supported: bool,
) -> Option<Transport> {
    let order: &[Transport] = match (ssh_supported, host.mosh) {
        (false, _) => &[Transport::Mosh],
        (true, true) => &[Transport::Mosh, Transport::Ssh],
        (true, false) => &[Transport::Ssh, Transport::Mosh],
    };
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for (i, transport) in order.iter().enumerate() {
            let label = format!("Connect with {}", transport.label());
            let button = if i == 0 {
                appearance::primary_button(ui, &label)
            } else {
                ui.button(label)
            };
            let hint = match transport {
                Transport::Mosh => {
                    "Needs mosh-server and a direct UDP path. Does not go through ProxyJump or ProxyCommand."
                }
                Transport::Ssh => {
                    "Uses your OpenSSH configuration, with ProxyJump and ProxyCommand (for example Teleport)."
                }
            };
            if button.on_hover_text(hint).clicked() {
                picked = Some(*transport);
            }
        }
    });
    picked
}

/// What `ssh -G` says about the host. It reads local files only.
fn resolved(host: &RemoteProject) -> String {
    ssh::unshared_arguments(&host.ssh)
        .ok()
        .and_then(|args| {
            let options = CommandOptions {
                timeout: Duration::from_secs(5),
                ..CommandOptions::default()
            };
            run_command(ssh::resolve_command(args, &host.ssh.host), options).ok()
        })
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

/// Blocking. An SSH terminal cannot show its own sign-in error for long,
/// so a batch call with the same strict checks connects first.
pub(super) fn open(
    paths: &Paths,
    host: RemoteProject,
    (transport, another): (Transport, bool),
) -> Result<String, String> {
    let project = host.id.clone();
    if transport == Transport::Ssh
        && let Err(error) = rpc(
            paths,
            Request::ProbeRemoteProject {
                project: host.clone(),
            },
        )
    {
        return Err(connect_error(&error.to_string(), &resolved(&host)));
    }
    let request = Request::CreateRemoteAgent(CreateRequest {
        project,
        transport,
        another,
    });
    match rpc(paths, request).map_err(|e| e.to_string())? {
        Response::Created(session) if worker(&session) => Ok(session.id),
        _ => Err(format!("Could not open a {} terminal.", transport.label())),
    }
}
