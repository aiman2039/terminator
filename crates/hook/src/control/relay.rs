//! `terminator-hook relay pair|devices|revoke ID|status`: iPhone app pairing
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
    remote_relay::{self, Connection, Control, Pairing, Reply, Status},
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
    /// Show a pairing QR code and approve the iPhone that scans it.
    Pair,
    /// List paired devices.
    Devices,
    /// Revoke a paired device by ID.
    Revoke { id: String },
    /// Show the relay connection status.
    Status,
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    let cli = RelayCli::parse_from(
        std::iter::once("terminator-hook relay".to_owned()).chain(args.iter().cloned()),
    );
    let paths = super::cli_paths(cli.data_dir, cli.runtime_dir)?;
    Ctl::connect(&paths)?.capability(remote_relay::CAPABILITY)?;
    let rpc_paths = paths.clone();
    let call = move |control| relay_call(&rpc_paths, control);
    match cli.command {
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
            if let Some(error) = &status.error {
                Output::line(error);
            }
            devices(&status);
            Ok(())
        }
    }
}

fn relay_call(paths: &terminator_core::Paths, control: Control) -> Result<Reply> {
    match rpc(paths, Request::RemoteRelay(control))?.checked()? {
        Response::RemoteRelay(reply) => Ok(*reply),
        _ => bail!("Unexpected daemon response"),
    }
}

fn devices(status: &Status) {
    if status.devices.is_empty() {
        Output::line("No paired iPhones");
    }
    for device in &status.devices {
        let online = if device.online { "\tonline" } else { "" };
        Output::line(format_args!("{}\t{}{online}", device.id, device.name));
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
