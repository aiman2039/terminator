//! Safe read-only Git execution for phone review.
//!
//! Every call runs with `GIT_OPTIONAL_LOCKS=0`, hooks off, external
//! diff/textconv off, a shared deadline and an output limit. No command here
//! writes to the repository.
use anyhow::{Context, Result, bail};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use terminator_core::{CommandOptions, run_command};

thread_local! {
    static CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Sets the cancellation flag for review work on this worker thread.
pub(super) fn set_cancel(flag: Option<Arc<AtomicBool>>) -> Option<Arc<AtomicBool>> {
    CANCEL.with(|slot| slot.replace(flag))
}

fn is_canceled() -> bool {
    CANCEL.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    })
}

/// Longest total time for one review operation (wall clock).
pub(super) const OVERALL_MS: u64 = 8_000;
/// Longest time for one Git call; the overall deadline can make it shorter.
const CALL_TIMEOUT: Duration = Duration::from_secs(4);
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

/// Time left for one command under a wall-clock deadline.
pub(super) fn remaining(deadline_ms: u64) -> Result<Duration> {
    if is_canceled() {
        bail!("Review canceled");
    }
    if deadline_ms == 0 {
        return Ok(CALL_TIMEOUT);
    }
    let now = crate::relay::now_ms();
    if now >= deadline_ms {
        bail!("Review timed out");
    }
    Ok(Duration::from_millis(deadline_ms.saturating_sub(now)).min(CALL_TIMEOUT))
}

/// A Git repository that contains the project folder.
pub(super) struct Repo {
    /// Repository top level, canonical.
    pub(super) root: PathBuf,
    /// Project folder inside the repository (`""` or `sub/`).
    pub(super) prefix: String,
    /// Canonical project folder.
    pub(super) project_root: PathBuf,
    pub(super) deadline_ms: u64,
}

impl Repo {
    pub(super) fn open(project: &Path, deadline_ms: u64) -> Result<Self> {
        let root = git_text_at(project, deadline_ms, &["rev-parse", "--show-toplevel"])?;
        let root = PathBuf::from(root.trim())
            .canonicalize()
            .context("Project folder not found")?;
        let prefix = git_text_at(project, deadline_ms, &["rev-parse", "--show-prefix"])?;
        let prefix = prefix.trim_end_matches(['\r', '\n']).to_owned();
        if !prefix.is_empty() {
            terminator_core::remote::validate_relative(&prefix)
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            reject_git_meta(&prefix)?;
        }
        let project_root = root.join(&prefix);
        Ok(Self {
            root,
            prefix,
            project_root,
            deadline_ms,
        })
    }

    /// Repository-relative path for a validated project-relative path.
    pub(super) fn git_path(&self, path: &str) -> String {
        format!("{}{}", self.prefix, path)
    }

    /// Turns an absolute path inside the project folder into a
    /// project-relative path; relative paths pass through validated.
    /// `.git` paths are refused for every review operation.
    pub(super) fn relative_path(&self, path: &str) -> Result<String> {
        let relative = self.resolve_relative(path)?;
        terminator_core::remote::validate_relative(&relative)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        reject_git_meta(&relative)?;
        Ok(relative)
    }

    fn resolve_relative(&self, path: &str) -> Result<String> {
        if !path.starts_with('/') {
            return Ok(path.to_owned());
        }
        let root = self.project_root.to_string_lossy();
        let root = root.trim_end_matches('/').to_owned();
        if path.trim_end_matches('/') == root {
            return Ok(String::new());
        }
        let prefix = format!("{root}/");
        if let Some(rest) = path.strip_prefix(&prefix) {
            return Ok(rest.to_owned());
        }
        let canonical = Path::new(path)
            .canonicalize()
            .with_context(|| "Path is outside the project folder")?;
        let text = canonical.to_string_lossy();
        text.strip_prefix(&prefix)
            .with_context(|| "Path is outside the project folder")
            .map(str::to_owned)
    }

    /// A path on disk under the project folder; the parent must not escape
    /// it through a symbolic link.
    pub(super) fn disk_path(&self, path: &str) -> Result<PathBuf> {
        let relative = self.relative_path(path)?;
        reject_git_meta(&relative)?;
        let joined = self.project_root.join(&relative);
        let parent = joined.parent().unwrap_or(&self.project_root);
        let canonical_parent = parent.canonicalize().with_context(|| {
            format!(
                "Folder not found: {}",
                relative.rsplit('/').next().unwrap_or(&relative)
            )
        })?;
        if !canonical_parent.starts_with(&self.project_root) {
            bail!("Path resolves outside the project folder");
        }
        Ok(canonical_parent.join(joined.file_name().context("Path has no file name")?))
    }

    /// Runs `git` in the repository with the review safety flags.
    pub(super) fn git(&self, args: &[&str], limit: usize) -> Result<Vec<u8>> {
        git_at(&self.root, self.deadline_ms, args, limit)
    }

    /// Runs `git` and returns text, or an empty string when the command fails.
    pub(super) fn git_optional(&self, args: &[&str], limit: usize) -> String {
        self.git(args, limit)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    }

    /// Git-ignored entries under `scope` (project-relative), with trailing
    /// slashes removed. An empty scope lists from the repository root.
    pub(super) fn ignored_entries(&self, scope: &str) -> Vec<String> {
        let scope = if scope.is_empty() {
            ".".to_owned()
        } else {
            self.git_path(scope)
        };
        let Ok(bytes) = self.git(
            &[
                "ls-files",
                "-z",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "--",
                &scope,
            ],
            1024 * 1024,
        ) else {
            return Vec::new();
        };
        nul_fields(&bytes)
            .into_iter()
            .filter_map(|raw| {
                let relative = if self.prefix.is_empty() {
                    raw
                } else {
                    raw.strip_prefix(&self.prefix)?.to_owned()
                };
                Some(relative.trim_end_matches('/').to_owned())
            })
            .collect()
    }

    /// True when Git ignores exactly `path` (project-relative).
    pub(super) fn ignored(&self, path: &str) -> bool {
        let path = path.trim_end_matches('/');
        self.ignored_entries(path).iter().any(|entry| entry == path)
    }
}

/// Rejects any path with a `.git` component.
pub(super) fn reject_git_meta(path: &str) -> Result<()> {
    if is_git_meta(path) {
        bail!("Path inside .git is not available");
    }
    Ok(())
}

/// True when a path has a `.git` component, in any letter case.
pub(super) fn is_git_meta(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| part.eq_ignore_ascii_case(".git"))
}

/// Hidden files and common key/secret names are never exposed by review.
pub(super) fn is_private_path(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| {
        let lower = part.to_ascii_lowercase();
        lower.starts_with('.')
            || lower.starts_with("id_rsa")
            || lower.starts_with("id_dsa")
            || lower.starts_with("id_ecdsa")
            || lower.starts_with("id_ed25519")
            || lower == "authorized_keys"
            || lower == "known_hosts"
            || lower.starts_with("credentials")
            || lower.starts_with("secrets")
            || lower.starts_with("secret.")
            || lower.ends_with(".secret")
            || lower.ends_with(".pem")
            || lower.ends_with(".key")
            || lower.ends_with(".p12")
            || lower.ends_with(".pfx")
            || lower.ends_with(".jks")
            || lower.ends_with(".keystore")
            || lower.ends_with(".kdbx")
            || lower.ends_with(".gpg")
            || lower.ends_with(".asc")
            || lower.ends_with(".ppk")
            || lower.ends_with(".ovpn")
    })
}

#[cfg(unix)]
fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    let fd: std::os::fd::OwnedFd = rustix::fs::open(
        path,
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NOFOLLOW,
        rustix::fs::Mode::empty(),
    )
    .map_err(std::io::Error::from)?;
    Ok(fd.into())
}

#[cfg(not(unix))]
fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Not a regular file",
        ));
    }
    std::fs::File::open(path)
}

/// Opens a regular file without following a symlink and returns its handle
/// and metadata from that handle.
pub(super) fn open_regular(
    path: &Path,
    display: &str,
) -> Result<(std::fs::File, std::fs::Metadata)> {
    let file = open_nofollow(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            anyhow::anyhow!("File not found: {display}")
        } else {
            anyhow::anyhow!("Not a regular file")
        }
    })?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        bail!("Not a regular file");
    }
    Ok((file, meta))
}

fn git_at(root: &Path, deadline_ms: u64, args: &[&str], limit: usize) -> Result<Vec<u8>> {
    let mut all: Vec<&str> = GLOBAL.to_vec();
    all.extend_from_slice(args);
    let command = terminator_core::git::command(root, &all);
    run(root, command, limit, deadline_ms)
}

fn git_text_at(root: &Path, deadline_ms: u64, args: &[&str]) -> Result<String> {
    let bytes = git_at(root, deadline_ms, args, 16 * 1024)?;
    String::from_utf8(bytes).context("Git output is not UTF-8")
}

/// Runs a command in `root` with inherited private Git variables removed.
fn run(root: &Path, mut command: Command, limit: usize, deadline_ms: u64) -> Result<Vec<u8>> {
    let timeout = remaining(deadline_ms)?;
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
            timeout,
            stdout_limit: limit,
            stderr_limit: STDERR_LIMIT,
            ..CommandOptions::default()
        },
    )
    .map_err(|error| anyhow::anyhow!("{}", clean_error(&error.to_string())))?;
    Ok(output.stdout)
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

/// Checks that `rev` names a commit (`rev^{commit}`).
pub(super) fn resolve_commit(repo: &Repo, rev: &str) -> Result<String> {
    let spec = format!("{rev}^{{commit}}");
    let out = repo.git_optional(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_in_the_past_is_refused() {
        assert!(remaining(1).is_err());
        assert!(remaining(0).is_ok());
    }

    #[test]
    fn private_paths_cover_hidden_keys_and_credentials() {
        for path in [
            ".env",
            "sub/.ssh/id_rsa",
            "server.key",
            "cert.pem",
            "id_ed25519",
            "credentials.json",
            "secrets.yaml",
            "bundle.p12",
        ] {
            assert!(is_private_path(path), "{path}");
        }
        for path in ["src/lib.rs", ".github/workflows/ci.yml"] {
            if path.starts_with('.') {
                assert!(is_private_path(path));
            } else {
                assert!(!is_private_path(path), "{path}");
            }
        }
    }

    #[test]
    fn git_meta_paths_are_refused_in_any_case() {
        for path in [".git", ".git/config", "sub/.GIT/HEAD", "a/.git"] {
            assert!(is_git_meta(path), "{path}");
            assert!(reject_git_meta(path).is_err());
        }
        for path in ["src/git.rs", ".github/workflows", "git/.gitignore"] {
            assert!(!is_git_meta(path), "{path}");
        }
    }
}
