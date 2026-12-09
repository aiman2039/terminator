//! Run folders in the data folder: `flows/RUN`. A run name is a plain
//! name, so it is never a path, and a run folder is made one time.
use anyhow::{Result, bail, ensure};
use std::path::{Path, PathBuf};
use terminator_core::{
    Paths,
    flow::{RUN_DIR, STATE_FILE, files::plain_name},
};

/// Makes the folder of an automatic run name (`NAME-SECONDS`, adding a
/// numeric suffix when two runs start in the same second).
pub(super) fn new_auto_run_dir(data: &Path, name: &str, second: u64) -> Result<(String, PathBuf)> {
    let base = format!("{name}-{second}");
    let runs = data.join(RUN_DIR);
    std::fs::create_dir_all(&runs)?;
    for suffix in 0..100u32 {
        let candidate = if suffix == 0 {
            base.clone()
        } else {
            format!("{base}-{suffix}")
        };
        if !plain_name(&candidate) {
            bail!("A run name must be letters, digits, '-' or '_'");
        }
        let dir = runs.join(&candidate);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((candidate, dir)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("Run {base} exists; try again")
}

/// Makes the folder of the new run `run` in the data folder. A run with
/// that name is never used again: the folder must not exist.
pub(super) fn new_run_dir(data: &Path, run: &str) -> Result<PathBuf> {
    ensure!(
        plain_name(run),
        "A run name must be letters, digits, '-' or '_'"
    );
    let runs = data.join(RUN_DIR);
    std::fs::create_dir_all(&runs)?;
    let dir = runs.join(run);
    match std::fs::create_dir(&dir) {
        Ok(()) => Ok(dir),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            bail!("Run {run} exists; try again")
        }
        Err(error) => Err(error.into()),
    }
}

/// The folder of the run `run`, which must have a state file.
pub(super) fn run_dir(paths: &Paths, run: &str) -> Result<PathBuf> {
    ensure!(
        plain_name(run),
        "A run name must be letters, digits, '-' or '_'"
    );
    let dir = paths.data.join(RUN_DIR).join(run);
    ensure!(dir.join(STATE_FILE).is_file(), "Unknown run");
    Ok(dir)
}
