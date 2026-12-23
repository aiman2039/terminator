//! Turns off the filter drivers of a repository for review Git calls.
//!
//! `git status` and `git diff` run the `clean` or `process` command of a
//! driver on changed files. The user's own drivers are off too: git-lfs
//! reads commands (`lfs.extension`) from the repository's configuration.
use super::run::{GLOBAL, run_checked};
use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;

/// More configured filters than this refuse the review.
const MAX_FILTERS: usize = 64;

/// Filter driver names in every configuration file Git reads here.
pub(super) fn configured(root: &Path, deadline_ms: u64) -> Result<Vec<String>> {
    let mut all: Vec<&str> = GLOBAL.to_vec();
    all.extend_from_slice(&[
        "config",
        "--null",
        "--name-only",
        "--get-regexp",
        "^filter[.]",
    ]);
    let command = terminator_core::git::command(root, &all);
    // Exit 1: no such key.
    let output = run_checked(root, command, (64 * 1024, deadline_ms, &[0, 1]), None)?;
    let mut names: Vec<String> = Vec::new();
    for key in output.stdout.split(|byte| *byte == 0) {
        let key = std::str::from_utf8(key).context("Git filter name is not UTF-8")?;
        if let Some((name, _)) = key
            .strip_prefix("filter.")
            .and_then(|rest| rest.rsplit_once('.'))
            && !names.iter().any(|known| known == name)
        {
            names.push(name.to_owned());
        }
    }
    if names.len() > MAX_FILTERS {
        bail!("This repository configures too many Git filters");
    }
    Ok(names)
}

/// Overrides every driver with an empty one. Environment entries keep names
/// with `=` intact, which `-c` would split.
pub(super) fn disable(command: &mut Command, filters: &[String]) {
    let mut count = 0usize;
    for name in filters {
        for (field, value) in [
            ("clean", ""),
            ("smudge", ""),
            ("process", ""),
            ("required", "false"),
        ] {
            command
                .env(
                    format!("GIT_CONFIG_KEY_{count}"),
                    format!("filter.{name}.{field}"),
                )
                .env(format!("GIT_CONFIG_VALUE_{count}"), value);
            count = count.saturating_add(1);
        }
    }
    command.env("GIT_CONFIG_COUNT", count.to_string());
}
