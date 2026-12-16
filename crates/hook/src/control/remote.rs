//! `terminator-hook remote pair|devices|revoke ID`: phone page pairing
//! from a terminal (`remote-reply-v1`). The code is printed once to this
//! terminal only; it is never put in argv or a URL.
use super::lookup::Ctl;
use crate::output::Output;
use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use terminator_core::{
    Request, Response, now,
    remote_reply::{self, Control, Reply},
    rpc,
};

#[derive(Parser)]
#[command(about = "Pair phones with the phone page, list or revoke them")]
struct RemoteCli {
    #[arg(long)]
    data_dir: Option<PathBuf>,
    #[arg(long)]
    runtime_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print a one-time pairing code (valid for 5 minutes).
    Pair,
    /// List paired devices and the listener status.
    Devices,
    /// Revoke a paired device by ID.
    Revoke { id: String },
}

pub(crate) fn run(args: &[String]) -> Result<()> {
    let cli = RemoteCli::parse_from(
        std::iter::once("terminator-hook remote".to_owned()).chain(args.iter().cloned()),
    );
    let paths = super::cli_paths(cli.data_dir, cli.runtime_dir)?;
    Ctl::connect(&paths)?.capability(remote_reply::CAPABILITY)?;
    let control = match cli.command {
        Command::Pair => Control::Pair,
        Command::Devices => Control::Devices,
        Command::Revoke { id } => Control::Revoke { id },
    };
    match rpc(&paths, Request::RemoteReply(control))?.checked()? {
        Response::RemoteReply(Reply::Pairing { code, expires }) => {
            let left = expires.saturating_sub(now());
            Output::line(format_args!("Pairing code: {}", code.expose()));
            Output::line(format_args!("Valid once, for {left} s."));
        }
        Response::RemoteReply(Reply::Status(status)) => {
            match (&status.listening, &status.error) {
                (Some(address), _) => Output::line(format_args!("Listening on http://{address}")),
                (None, Some(error)) => Output::line(error),
                (None, None) => Output::line("Phone page is off"),
            }
            for device in status.devices {
                Output::line(format_args!("{}\t{}", device.id, device.name));
            }
        }
        _ => bail!("Unexpected daemon response"),
    }
    Ok(())
}
