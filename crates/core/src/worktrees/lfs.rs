//! Finds out before a checkout whether the repository needs Git LFS and has it.
use super::{Result, WorktreeError, git_executable, run};
use crate::{CommandOptions, run_command};
use std::path::{Path, PathBuf};

pub(super) fn preflight_common(common: &Path, revision: &str) -> Result<()> {
    if !needs_lfs(common, revision)? {
        return Ok(());
    }
    let dirs: Vec<PathBuf> = std::env::split_paths(crate::command_path()).collect();
    preflight_with(common, revision, &dirs)
}

pub(super) fn preflight_with(common: &Path, revision: &str, dirs: &[PathBuf]) -> Result<()> {
    if needs_lfs(common, revision)? && crate::find_executable_in("git-lfs", dirs).is_none() {
        return Err(WorktreeError::MissingTool {
            program: "git-lfs".to_owned(),
            hint: "This repository uses Git LFS. Install Git LFS (for example `brew install git-lfs`) or add its folder to PATH.".to_owned(),
        });
    }
    Ok(())
}

/// Whether attributes in `revision` use a Git LFS filter. This checks every
/// tracked `.gitattributes`, the repository info file, and the global
/// attributes files, so nested or branch-added attributes are found too.
pub(super) fn needs_lfs(common: &Path, revision: &str) -> Result<bool> {
    if std::fs::read_to_string(common.join("info").join("attributes"))
        .is_ok_and(|text| text.lines().any(line_uses_lfs_filter))
    {
        return Ok(true);
    }
    for path in global_attribute_files(common) {
        if std::fs::read_to_string(path).is_ok_and(|text| text.lines().any(line_uses_lfs_filter)) {
            return Ok(true);
        }
    }
    let mut command = crate::command(git_executable()?);
    command
        .arg("--git-dir")
        .arg(dunce::simplified(common))
        .args(["ls-tree", "-r", "-z", "--name-only", revision]);
    let output = run_command(
        command,
        CommandOptions {
            timeout: std::time::Duration::from_secs(30),
            stdout_limit: 8 * 1024 * 1024,
            ..Default::default()
        },
    )?;
    for raw in output.stdout.split(|byte| *byte == 0) {
        if raw.is_empty() {
            continue;
        }
        let path = String::from_utf8_lossy(raw);
        if !path.ends_with(".gitattributes") {
            continue;
        }
        let spec = format!("{revision}:{path}");
        let bytes = run(common, &["show".as_ref(), spec.as_ref()])?;
        if String::from_utf8_lossy(&bytes)
            .lines()
            .any(line_uses_lfs_filter)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn global_attribute_files(common: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(git) = git_executable() {
        let mut command = crate::command(git);
        command
            .arg("--git-dir")
            .arg(dunce::simplified(common))
            .args(["config", "--path", "--get", "core.attributesFile"]);
        if let Ok(output) = run_command(
            command,
            CommandOptions {
                timeout: std::time::Duration::from_secs(30),
                stdout_limit: 64 * 1024,
                accepted_exit_codes: Some(vec![0, 1]),
                ..Default::default()
            },
        ) && output.status.success()
        {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !path.is_empty() {
                files.push(PathBuf::from(path));
            }
        }
    }
    if let Ok(text) = std::fs::read_to_string(common.join("config.worktree")) {
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=')
                && key.trim().eq_ignore_ascii_case("attributesfile")
            {
                let value = value.trim().trim_matches('"');
                if !value.is_empty() {
                    files.push(PathBuf::from(value));
                }
            }
        }
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|base| base.home_dir().join(".config")));
    if let Some(config) = config {
        files.push(config.join("git").join("attributes"));
    }
    files
}

fn line_uses_lfs_filter(line: &str) -> bool {
    let line = line.trim();
    !line.starts_with('#')
        && line.split_whitespace().any(|token| {
            token
                .strip_prefix("filter=")
                .is_some_and(|value| value == "lfs")
        })
}
