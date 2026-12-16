//! `terminator-hook plugin install|list|remove`: data-only plugins in
//! `$config/plugins/<id>`. Install takes a local folder or `.zip` only;
//! nothing is downloaded. A new plugin stays off until the user enables it
//! in Settings → Plugins after seeing its commands. No MCP tool calls this.
use crate::output::Output;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use terminator_core::{Paths, appearance, generations};

#[derive(Parser)]
#[command(about = "Data-only plugins: themes, tasks, flows and launch layouts")]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Install a plugin from a local folder or .zip file. It stays off
    /// until it is enabled in Settings → Plugins.
    Install { path: PathBuf },
    /// List the installed plugins, on or off, with their errors.
    List,
    /// Remove an installed plugin by its ID.
    Remove { id: String },
}

/// The plugins folder next to the user's `config.toml`.
pub(crate) fn plugins_for(paths: &Paths) -> Result<PathBuf> {
    let config = appearance::config_path(paths)?;
    terminator_plugins::plugins_dir(&config).context("No config folder")
}

/// Flow `name` of plugin `id`, for `flow run --plugin`: only while the
/// plugin is enabled with this exact content.
pub(crate) fn enabled_flow(
    paths: &Paths,
    id: &str,
    name: &str,
) -> Result<terminator_core::flow::Flow> {
    terminator_plugins::enabled_flow(&plugins_for(paths)?, &paths.data, (id, name))
        .map_err(anyhow::Error::msg)
}

/// The plugins folder and the data folder.
fn folders(data_dir: Option<PathBuf>) -> Result<(PathBuf, PathBuf)> {
    let paths = generations::workspace_paths(&match data_dir {
        Some(path) => Paths::at(std::path::absolute(path)?),
        None => Paths::discover()?,
    })?;
    Ok((plugins_for(&paths)?, paths.data))
}

pub fn run(args: &[String]) -> Result<()> {
    let cli = Cli::parse_from(
        std::iter::once("terminator-hook plugin".to_owned()).chain(args.iter().cloned()),
    );
    let (plugins, data) = folders(cli.data_dir)?;
    match cli.command {
        Command::Install { path } => {
            let plugin = terminator_plugins::install(&path, &plugins)?;
            Output::line(format_args!(
                "Installed {} in {}. Enable it in Settings → Plugins after you read its commands.",
                plugin.folder,
                plugin.dir.display()
            ));
        }
        Command::Remove { id } => {
            terminator_plugins::remove(&plugins, &id)?;
            Output::line(format_args!("Removed {id}"));
        }
        Command::List => list(&plugins, &data),
    }
    Ok(())
}

fn list(plugins: &Path, data: &Path) {
    let enabled = terminator_plugins::enabled(data);
    for plugin in terminator_plugins::load_all(plugins) {
        let line = match &plugin.loaded {
            Ok(loaded) => format!(
                "{}\t{}\t{}\t{}",
                plugin.folder,
                loaded.manifest.version,
                if plugin.enabled(&enabled) {
                    "on"
                } else {
                    "off"
                },
                loaded.manifest.name
            ),
            Err(error) => format!("{}\t-\tdisabled\t{error}", plugin.folder),
        };
        Output::line(line);
    }
}
