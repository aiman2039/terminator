//! New task on an SSH host (`ssh-worktree-v1`): one explicit
//! `git worktree add` over OpenSSH beside the host's project folder, and a
//! read-only summary of a remote checkout. Nothing is installed on the host,
//! and typed values never reach Git as options.
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// `Request::SshWorktreeAdd` and [`super::Operation::WorktreeSummary`].
pub const CAPABILITY: &str = "ssh-worktree-v1";
/// Cap of the one OpenSSH call that adds the worktree.
pub const ADD_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest branch name or start revision accepted.
pub const MAX_NAME_LEN: usize = 255;

/// Why a remote worktree request is refused before SSH runs.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum WorktreeError {
    #[error("Invalid branch name")]
    InvalidBranch { branch: String },
    #[error("Invalid starting revision")]
    InvalidStart { revision: String },
    #[error("The worktree folder must be a new folder beside the host's project folder")]
    InvalidSibling { sibling: String },
}

/// `Request::SshWorktreeAdd`: a new worktree of saved SSH project `host`
/// at `sibling`, on the new `branch` from `start`. The daemon refuses it
/// when `root` is no longer the host's folder. `shell_command` becomes the
/// new host entry's Terminal command (for example [`tmux_command`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddRequest {
    pub host: String,
    pub root: String,
    pub branch: String,
    pub start: String,
    pub sibling: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_command: Option<String>,
}

/// The reply: the new SSH project and the commit the task starts at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub project: String,
    pub commit: String,
}

/// What one remote checkout looks like, read-only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Full hash of HEAD; empty before the first commit.
    pub head: String,
    /// Unix seconds of the HEAD commit; 0 when unknown.
    pub time: u64,
    pub subject: String,
    /// Tracked or untracked changes exist.
    pub dirty: bool,
    /// `tmux` is on the host's PATH.
    pub tmux: bool,
}

/// A typed value that Git reads as a name: one non-empty line without
/// spaces that cannot become an option or a `@{-N}` shorthand.
fn plain_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_NAME_LEN
        && !value.starts_with('-')
        && !value.contains("@{")
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn valid_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 4096
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|s| s == ".." || s == ".")
}

/// `/a/b` → (`/a`, `b`); `None` for `/` or a path ending in `/`.
fn split_leaf(path: &str) -> Option<(&str, &str)> {
    let (parent, leaf) = path.rsplit_once('/')?;
    (!leaf.is_empty()).then_some((if parent.is_empty() { "/" } else { parent }, leaf))
}

/// Checks the request before SSH runs: the branch and start are plain
/// names, and `sibling` is a new folder in the same parent as `root`.
pub fn validate(root: &str, sibling: &str, branch: &str, start: &str) -> Result<(), WorktreeError> {
    if !plain_name(branch) {
        return Err(WorktreeError::InvalidBranch {
            branch: branch.to_owned(),
        });
    }
    if !plain_name(start) {
        return Err(WorktreeError::InvalidStart {
            revision: start.to_owned(),
        });
    }
    let root = root.trim_end_matches('/');
    let sibling_ok = valid_path(sibling)
        && valid_path(root)
        && sibling != root
        && split_leaf(sibling)
            .zip(split_leaf(root))
            .is_some_and(|((parent, _), (root_parent, _))| parent == root_parent);
    if !sibling_ok {
        return Err(WorktreeError::InvalidSibling {
            sibling: sibling.to_owned(),
        });
    }
    Ok(())
}

/// The default folder for `branch`: beside `root`, named like the branch
/// with `/` as `-` (the local New task rule).
#[must_use]
pub fn default_sibling(root: &str, branch: &str) -> String {
    let root = root.trim_end_matches('/');
    let leaf = branch.replace('/', "-");
    let leaf = if leaf.is_empty() {
        "terminator-task"
    } else {
        &leaf
    };
    match split_leaf(root) {
        Some(("/", _)) | None => format!("/{leaf}"),
        Some((parent, _)) => format!("{parent}/{leaf}"),
    }
}

/// The last component of `path`, for the new host entry's name.
#[must_use]
pub fn leaf(path: &str) -> &str {
    split_leaf(path.trim_end_matches('/')).map_or(path, |(_, leaf)| leaf)
}

/// `tmux new -A -s NAME` with a session name made of letters, digits, `-`
/// and `_` only, so the saved Terminal command needs no quoting.
#[must_use]
pub fn tmux_command(task: &str) -> String {
    let name: String = task
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches('-');
    format!(
        "tmux new -A -s {}",
        if name.is_empty() { "task" } else { name }
    )
}

const CLEAN_ENV: &str = "unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES;";
const GIT: &str = "git --no-pager -c core.hooksPath=/dev/null -c core.fsmonitor=false";

/// POSIX script for one SSH call: refuse an existing folder, check the
/// branch with `git check-ref-format --branch`, resolve the start to a
/// commit, then `git worktree add -b BRANCH -- SIBLING COMMIT`. Every value
/// is quoted and follows `--`, `--branch`, `-b` or `--end-of-options`.
/// Prints the start commit on success. Call [`validate`] first.
#[must_use]
pub fn add_script(root: &str, sibling: &str, branch: &str, start: &str) -> String {
    let q = crate::quote;
    let (root, sibling, branch) = (q(root), q(sibling), q(branch));
    let start = q(&format!("{start}^{{commit}}"));
    format!(
        "{CLEAN_ENV} cd -- {root} || exit 3; \
         if [ -e {sibling} ] || [ -L {sibling} ]; then echo 'Worktree destination already exists' >&2; exit 3; fi; \
         {GIT} check-ref-format --branch {branch} >/dev/null 2>&1 || {{ echo 'Invalid branch name' >&2; exit 3; }}; \
         commit=$({GIT} rev-parse --verify --quiet --end-of-options {start}) || {{ echo 'Invalid starting revision' >&2; exit 3; }}; \
         {GIT} worktree add --quiet --no-track -b {branch} -- {sibling} \"$commit\" >&2 || exit 4; \
         printf '%s\\n' \"$commit\""
    )
}

/// The start commit [`add_script`] printed.
pub fn parse_commit(stdout: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(stdout).ok()?;
    let commit = text.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    (matches!(commit.len(), 40 | 64) && commit.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| commit.to_owned())
}

/// Read-only POSIX script: branch, HEAD hash, time and subject, a dirty
/// mark and whether `tmux` exists, one per line. Fails outside a checkout.
#[must_use]
pub fn summary_script(root: &str) -> String {
    let root = crate::quote(root);
    format!(
        "{CLEAN_ENV} cd -- {root} || exit 3; \
         {GIT} --no-optional-locks rev-parse --is-inside-work-tree >/dev/null 2>&1 || {{ echo 'Not a Git checkout' >&2; exit 3; }}; \
         {GIT} symbolic-ref --quiet --short HEAD || echo; \
         {GIT} log -1 --format='%H%n%ct%n%s' 2>/dev/null || printf '\\n0\\n\\n'; \
         if [ -n \"$({GIT} --no-optional-locks status --porcelain=v1 --untracked-files=normal 2>/dev/null | head -c 1)\" ]; then echo dirty; else echo clean; fi; \
         if command -v tmux >/dev/null 2>&1; then echo tmux; else echo no-tmux; fi"
    )
}

/// Parses [`summary_script`] output.
pub fn parse_summary(stdout: &[u8]) -> Option<Summary> {
    let text = std::str::from_utf8(stdout).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let [branch, head, time, subject, dirty, tmux] = lines.as_slice() else {
        return None;
    };
    Some(Summary {
        branch: Some(branch.trim().to_owned()).filter(|b| !b.is_empty()),
        head: head.trim().to_owned(),
        time: time.trim().parse().unwrap_or(0),
        subject: subject.trim().to_owned(),
        dirty: *dirty == "dirty",
        tmux: *tmux == "tmux",
    })
}

#[cfg(test)]
#[path = "worktree_tests.rs"]
mod tests;
