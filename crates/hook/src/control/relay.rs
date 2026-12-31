//! `terminator-hook relay`: iPhone app setup and pairing
//! from a terminal (`remote-relay-v1`). The QR code holds the pairing secret;
//! it is printed to this terminal only, never put in argv or a log. Approve
//! needs a typed `y` after both sides show the same code.
use super::lookup::Ctl;
use crate::output::Output;
use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::time::Duration;
use terminator_core::{
    Request, Response,
    remote_relay::{self, Connection, Control, Pairing, Reply, Scope, Status},
    rpc,
};

#[derive(Parser)]
#[command(about = "Pair the iPhone app through the relay, list or revoke devices")]
struct RelayCli {
    #[arg(long)]
    data_dir: Option<PathBuf>,
    #[arg(long)]
    runtime_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Enable the relay with the saved URL or a new wss:// URL.
    Enable {
        #[arg(long)]
        url: Option<String>,
    },
    /// Disable the relay without removing paired devices.
    Disable,
    /// Allow or block terminal access on this computer.
    Terminal { mode: Switch },
    /// Set access to notices, view or control. Control permits shell input.
    Scope {
        #[arg(allow_hyphen_values = true)]
        id: String,
        #[arg(value_parser = parse_scope)]
        scope: Scope,
    },
    /// Show a pairing QR code and approve the iPhone that scans it.
    Pair,
    /// List paired devices.
    Devices,
    /// Revoke a paired device by ID.
    Revoke {
        #[arg(allow_hyphen_values = true)]
        id: String,
    },
    /// Show the relay connection status.
    Status,
}

#[derive(Clone, clap::ValueEnum)]
enum Switch {
    On,
    Off,
}

fn parse_scope(value: &str) -> Result<Scope, String> {
    match value {
        "notices" => Ok(Scope::Notices),
        "view" => Ok(Scope::View),
        "control" => Ok(Scope::Control),
        _ => Err("Choose notices, view or control".into()),
    }
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    let cli = RelayCli::parse_from(
        std::iter::once("terminator-hook relay".to_owned()).chain(args.iter().cloned()),
    );
    let paths = super::cli_paths(cli.data_dir, cli.runtime_dir)?;
    let ctl = Ctl::connect(&paths)?;
    ctl.capability(remote_relay::CAPABILITY)?;
    let call = |control| relay_call(&ctl.paths, control);
    match cli.command {
        Command::Scope { id, scope } => {
            ctl.capability(remote_relay::terminal::CAPABILITY)?;
            devices(&call(Control::SetScope { id, scope })?.status);
            Ok(())
        }
        Command::Enable { url } => update(&ctl, remote_relay::Update::Enable(url)),
        Command::Disable => update(&ctl, remote_relay::Update::Disable),
        Command::Terminal { mode } => {
            ctl.capability(remote_relay::terminal::CAPABILITY)?;
            let enabled = matches!(mode, Switch::On);
            update(&ctl, remote_relay::Update::Terminal(enabled))
        }
        Command::Pair => pair(&call),
        Command::Devices => {
            devices(&call(Control::Status)?.status);
            Ok(())
        }
        Command::Revoke { id } => {
            devices(&call(Control::Revoke { id })?.status);
            Ok(())
        }
        Command::Status => {
            let status = call(Control::Status)?.status;
            let connection = match status.connection {
                Connection::Off => "off",
                Connection::Connecting => "connecting",
                Connection::Connected => "connected",
            };
            Output::line(format_args!("Relay: {connection}"));
            let terminal = ctl.state.settings.remote_relay.terminal;
            Output::line(format_args!("Terminal access: {terminal}"));
            if let Some(error) = &status.error {
                Output::line(error);
            }
            devices(&status);
            Ok(())
        }
    }
}

fn update(ctl: &Ctl, change: remote_relay::Update) -> Result<()> {
    ctl.capability(remote_relay::UPDATE_CAPABILITY)?;
    rpc(&ctl.paths, Request::RelaySettings(change))?.checked()?;
    Ok(())
}

fn relay_call(paths: &terminator_core::Paths, control: Control) -> Result<Reply> {
    match rpc(paths, Request::RemoteRelay(control))?.checked()? {
        Response::RemoteRelay(reply) => Ok(*reply),
        _ => bail!("Unexpected daemon response"),
    }
}

fn expiry(expires: Option<u64>, now: u64) -> String {
    match expires {
        None => String::new(),
        Some(end) if end <= now => "\texpired".into(),
        Some(end) => format!("\texpires in {}s", end.saturating_sub(now)),
    }
}

fn devices(status: &Status) {
    if status.devices.is_empty() {
        Output::line("No paired iPhones");
    }
    for device in &status.devices {
        let online = if device.online { "\tonline" } else { "" };
        Output::line(format_args!(
            "{}\t{}\t{:?}{online}{}",
            device.id,
            device.name,
            device.scope,
            expiry(device.scope_expires, terminator_core::now())
        ));
    }
}

fn pair(call: &dyn Fn(Control) -> Result<Reply>) -> Result<()> {
    let reply = call(Control::Pair)?;
    let Some(url) = reply.pairing_url else {
        bail!("The daemon did not open pairing");
    };
    Output::line("Scan this code with the Terminator iPhone app:");
    Output::line(qr_text(url.expose()));
    loop {
        std::thread::sleep(Duration::from_secs(1));
        match call(Control::Status)?.status.pairing {
            Pairing::Waiting { .. } | Pairing::Idle => {}
            Pairing::Confirm { name, .. } => {
                Output::text(format_args!(
                    "Approve iPhone {name}? Type the 6-digit code shown on the iPhone: "
                ));
                let Some(code) = read_code() else {
                    call(Control::Cancel)?;
                    bail!("Pairing cancelled");
                };
                if let Err(error) = call(Control::Approve { code }) {
                    Output::line(format_args!("{error}"));
                }
            }
            Pairing::Done { name } => {
                Output::line(format_args!("Paired {name}."));
                return Ok(());
            }
            Pairing::Failed { reason } => bail!("{reason}"),
        }
    }
}

/// Reads the 6-digit code typed by the user; empty cancels.
fn read_code() -> Option<String> {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return None;
    }
    let code: String = answer
        .trim()
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(6)
        .collect();
    (code.len() == 6).then_some(code)
}

/// The QR code as half-block characters, two modules per character row,
/// dark on a light terminal background with a quiet zone.
fn qr_text(text: &str) -> String {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return text.to_owned();
    };
    let width = code.width();
    let colors = code.to_colors();
    let quiet = 2usize;
    let dark = |x: usize, y: usize| -> bool {
        let inside = |v: usize| v.checked_sub(quiet).filter(|v| *v < width);
        match (inside(x), inside(y)) {
            (Some(x), Some(y)) => y
                .checked_mul(width)
                .and_then(|i| i.checked_add(x))
                .and_then(|i| colors.get(i))
                .is_some_and(|c| *c == qrcode::Color::Dark),
            _ => false,
        }
    };
    let side = width.saturating_add(quiet.saturating_mul(2));
    let mut out = String::new();
    for row in (0..side).step_by(2) {
        for x in 0..side {
            // Light modules are drawn as full blocks: works on dark terminals.
            out.push(match (dark(x, row), dark(x, row.saturating_add(1))) {
                (false, false) => '█',
                (false, true) => '▀',
                (true, false) => '▄',
                (true, true) => ' ',
            });
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ids_can_start_with_a_dash() {
        let phone = "-123456789012345678901";
        let cli = RelayCli::try_parse_from(["relay", "scope", phone, "view"]).unwrap();
        assert!(matches!(cli.command, Command::Scope { id, .. } if id == phone));
        let cli = RelayCli::try_parse_from(["relay", "revoke", phone]).unwrap();
        assert!(matches!(cli.command, Command::Revoke { id } if id == phone));
    }

    #[test]
    fn expiry_shows_remaining_time_only_for_timed_access() {
        assert_eq!(expiry(None, 10), "");
        assert_eq!(expiry(Some(15), 10), "\texpires in 5s");
        assert_eq!(expiry(Some(10), 10), "\texpired");
    }

    #[test]
    fn access_requires_an_explicit_level() {
        for args in [
            vec!["relay", "terminal"],
            vec!["relay", "scope", "phone"],
            vec!["relay", "scope", "phone", "admin"],
        ] {
            assert!(RelayCli::try_parse_from(args).is_err());
        }
        for (name, expected) in [
            ("notices", Scope::Notices),
            ("view", Scope::View),
            ("control", Scope::Control),
        ] {
            let cli = RelayCli::try_parse_from(["relay", "scope", "phone", name]).unwrap();
            assert!(matches!(cli.command, Command::Scope { id, scope }
                if id == "phone" && scope == expected));
        }
    }

    #[test]
    fn qr_text_has_one_line_per_two_module_rows() {
        let text = super::qr_text("terminator://pair?r=wss%3A%2F%2Frelay.test&room=x");
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() > 10);
        assert!(
            lines
                .iter()
                .all(|l| l.chars().count() == lines[0].chars().count())
        );
    }
}
