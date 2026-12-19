//! Safe read-only Git execution for phone review.
//!
//! Every call runs with `GIT_OPTIONAL_LOCKS=0`, hooks off, external
//! diff/textconv off, a short timeout and an output limit. No command here
//! writes to the repository.
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use terminator_core::{CommandOptions, run_command};

/// One review Git call must answer within this time.
pub(super) const TIMEOUT: Duration = Duration::from_secs(10);
const STDERR_LIMIT: usize = 8 * 1024;
const GLOBAL: &[&str] = &[
    "--no-pager",
    "--no-optional-locks",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "diff.external=",
    "-c",
    "core.quotepath=false",
];

/// A Git repository that contains the project folder.
pub(super) struct Repo {
    /// Repository top level, canonical.
    pub(super) root: PathBuf,
    /// Project folder inside the repository (`""` or `sub/`).
    pub(super) prefix: String,
    /// Canonical project folder.
    pub(super) project_root: PathBuf,
}

impl Repo {
    pub(super) fn open(project: &Path) -> Result<Self> {
        let root = git_text(project, &["rev-parse", "--show-toplevel"], 16 * 1024)?;
        let root = PathBuf::from(root.trim())
            .canonicalize()
            .context("Project folder not found")?;
        let prefix = git_text(project, &["rev-parse", "--show-prefix"], 16 * 1024)?;
        let prefix = prefix.trim_end_matches(['\r', '\n']).to_owned();
        if !prefix.is_empty() {
            terminator_core::remote::validate_relative(&prefix)
                .map_err(|error| anyhow::anyhow!("{error}"))?;
        }
        let project_root = root.join(&prefix);
        Ok(Self {
            root,
            prefix,
            project_root,
        })
    }

    /// Repository-relative path for a validated project-relative path.
    pub(super) fn git_path(&self, path: &str) -> String {
        format!("{}{}", self.prefix, path)
    }

    /// Turns an absolute path inside the project folder into a
    /// project-relative path; relative paths pass through validated.
    pub(super) fn relative_path(&self, path: &str) -> Result<String> {
        if !path.starts_with('/') {
            terminator_core::remote::validate_relative(path)
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            return Ok(path.to_owned());
        }
        let root = self.project_root.to_string_lossy();
        let root = root.trim_end_matches('/').to_owned();
        if path.trim_end_matches('/') == root {
            return Ok(String::new());
        }
        let prefix = format!("{root}/");
        let relative = if let Some(rest) = path.strip_prefix(&prefix) {
            rest.to_owned()
        } else {
            let canonical = Path::new(path)
                .canonicalize()
                .with_context(|| "Path is outside the project folder")?;
            let text = canonical.to_string_lossy();
            text.strip_prefix(&prefix)
                .with_context(|| "Path is outside the project folder")?
                .to_owned()
        };
        terminator_core::remote::validate_relative(&relative)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        Ok(relative)
    }

    /// A path on disk under the project folder; the parent must not escape
    /// it through a symbolic link.
    pub(super) fn disk_path(&self, path: &str) -> Result<PathBuf> {
        terminator_core::remote::validate_relative(path)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let joined = self.project_root.join(path);
        let parent = joined.parent().unwrap_or(&self.project_root);
        let canonical_parent = parent.canonicalize().with_context(|| {
            format!(
                "Folder not found: {}",
                path.rsplit('/').next().unwrap_or(path)
            )
        })?;
        if !canonical_parent.starts_with(&self.project_root) {
            bail!("Path resolves outside the project folder");
        }
        Ok(canonical_parent.join(joined.file_name().context("Path has no file name")?))
    }
}

/// Runs `git` in `root` with the review safety flags and a bounded output.
pub(super) fn git(root: &Path, args: &[&str], limit: usize) -> Result<Vec<u8>> {
    let mut all: Vec<&str> = GLOBAL.to_vec();
    all.extend_from_slice(args);
    let command = terminator_core::git::command(root, &all);
    run(root, command, limit)
}

/// Runs a command in `root` with inherited private Git variables removed.
fn run(root: &Path, mut command: Command, limit: usize) -> Result<Vec<u8>> {
    command.current_dir(root);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_EXTERNAL_DIFF",
        "GIT_DIFF_OPTS",
    ] {
        command.env_remove(key);
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    let output = run_command(
        command,
        CommandOptions {
            timeout: TIMEOUT,
            stdout_limit: limit,
            stderr_limit: STDERR_LIMIT,
            ..CommandOptions::default()
        },
    )
    .map_err(|error| anyhow::anyhow!("{}", clean_error(&error.to_string())))?;
    Ok(output.stdout)
}

/// Runs `git` and returns its text output, or an empty string when the
/// command fails (for optional reads such as a missing upstream).
pub(super) fn git_optional(root: &Path, args: &[&str], limit: usize) -> String {
    git(root, args, limit)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

fn git_text(root: &Path, args: &[&str], limit: usize) -> Result<String> {
    let bytes = git(root, args, limit)?;
    String::from_utf8(bytes).context("Git output is not UTF-8")
}

/// First line of a Git failure, bounded so it fits a relay response.
pub(super) fn clean_error(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Git failed");
    let line = line
        .strip_prefix("fatal: ")
        .or_else(|| line.strip_prefix("error: "))
        .unwrap_or(line);
    let line: String = line.chars().take(200).collect();
    if line.to_ascii_lowercase().contains("not a git repository") {
        "This project is not a Git repository.".into()
    } else {
        line
    }
}

/// Checks that `rev` names a commit (`rev^{commit}`). Only hashes and
/// simple branch names from validated calls are passed here.
pub(super) fn resolve_commit(repo: &Repo, rev: &str) -> Result<String> {
    let spec = format!("{rev}^{{commit}}");
    let out = git_optional(
        &repo.root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
        4096,
    );
    let hash = out.trim();
    if env_hash(hash) {
        Ok(hash.to_owned())
    } else {
        bail!("No matching commit")
    }
}

fn env_hash(text: &str) -> bool {
    (4..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Truncates `text` to at most `max` bytes on a character boundary.
pub(super) fn truncate(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let end = text
        .char_indices()
        .map(|(index, _)| index)
        .take_while(|index| *index <= max)
        .last()
        .unwrap_or(0);
    (text.get(..end).unwrap_or_default().to_owned(), true)
}

/// Splits NUL-delimited paths into UTF-8 strings, bounded.
pub(super) fn nul_fields(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect()
}
