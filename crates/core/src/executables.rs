//! Search for installed programs on PATH and in the usual install folders.
use std::{
    ffi::{OsStr, OsString},
    io::{BufRead, BufReader, IsTerminal},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Once, OnceLock, mpsc},
    time::Duration,
};

use crate::signals::{ProcSignal, signal_group};

/// Shell startup files and `--help` get this long.
const PROBE_LIMIT: Duration = Duration::from_secs(5);
/// Set on child processes that already got the merged PATH.
pub(crate) const PATH_READY_ENV: &str = "TERMINATOR_PATH_READY";
static BASE_PATH: OnceLock<OsString> = OnceLock::new();
static FULL_PATH: OnceLock<OsString> = OnceLock::new();
static PROBE_STARTED: Once = Once::new();
#[cfg(unix)]
const BEGIN: &str = "terminator-env-begin";
#[cfg(unix)]
const END: &str = "terminator-env-end";

/// PATH for processes that the app or daemon starts without a terminal.
///
/// The base value is current PATH plus the usual install folders, available
/// immediately. On Unix a login-shell probe runs once in the background and
/// upgrades it with the user's own PATH when it answers. It never blocks the
/// caller, and processes in a user terminal or with an inherited merged PATH
/// do not start it.
#[must_use]
pub fn command_path() -> &'static OsStr {
    if let Some(full) = FULL_PATH.get() {
        return full.as_os_str();
    }
    let base = BASE_PATH.get_or_init(|| merge(None, std::env::var_os("PATH")));
    PROBE_STARTED.call_once(start_path_probe);
    base.as_os_str()
}

fn start_path_probe() {
    if !probe_allowed() {
        return;
    }
    #[cfg(unix)]
    {
        let Some(shell) = std::env::var_os("SHELL") else {
            return;
        };
        let current = std::env::var_os("PATH");
        let _ = std::thread::Builder::new()
            .name("terminator-path-probe".into())
            .spawn(move || {
                if let Some(shell_path) = shell_path(&shell, PROBE_LIMIT) {
                    let _ = FULL_PATH.set(merge(Some(shell_path), current));
                }
            });
    }
    #[cfg(not(unix))]
    let _ = ();
}

fn probe_allowed() -> bool {
    std::env::var_os(PATH_READY_ENV).is_none()
        && std::env::var_os("TERMINATOR_SESSION_ID").is_none()
        && !std::io::stdin().is_terminal()
        && std::env::var_os("SHELL").is_some()
}

/// `command` with the user's PATH and the usual install folders.
#[must_use]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    apply_command_path(&mut command);
    command
}

/// Set the user's PATH on an existing command.
pub fn apply_command_path(command: &mut Command) -> &mut Command {
    command.env("PATH", command_path()).env(PATH_READY_ENV, "1")
}

/// `program` on [`command_path`], for preflight checks.
#[must_use]
pub fn find_command(program: &str) -> Option<PathBuf> {
    find_executable(program)
}

/// `shell`, then `current`, then the usual install folders, each once.
fn merge(shell: Option<OsString>, current: Option<OsString>) -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let known = [shell, current.clone()];
    let mut found: Vec<PathBuf> = known
        .iter()
        .flatten()
        .flat_map(std::env::split_paths)
        .collect();
    found.extend(install_dirs());
    for dir in found {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or_else(|_| current.unwrap_or_default())
}

/// PATH after the startup files of a login, interactive `shell`: the PATH
/// of the user's own terminals. `None` when it gives no answer in `limit`.
#[cfg(unix)]
fn shell_path(shell: &OsStr, limit: Duration) -> Option<OsString> {
    let mut command = Command::new(shell);
    command
        .args(["-l", "-i", "-c"])
        .arg(format!("echo {BEGIN}; /usr/bin/env; echo {END}"))
        .env("TERM", "dumb");
    let lines = command_lines(command, limit, |line| line == END)?;
    lines
        .iter()
        .skip_while(|line| *line != BEGIN)
        .find_map(|line| line.strip_prefix("PATH="))
        .filter(|path| !path.is_empty())
        .map(OsString::from)
}

/// Output lines of `command` until `last` or its end. The process and its
/// children are stopped then. `None` after `limit`.
pub fn command_lines(
    mut command: Command,
    limit: Duration,
    last: impl Fn(&str) -> bool + Send + 'static,
) -> Option<Vec<String>> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_remove("TERMINATOR_SESSION_ID")
        .env_remove("TERMINATOR_SESSION_TOKEN");
    // Its own session: an interactive shell cannot take the terminal.
    terminator_sys::detach_session(&mut command);
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = Vec::new();
        for line in BufReader::new(stdout)
            .split(b'\n')
            .map_while(std::result::Result::ok)
        {
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            let done = last(&line);
            lines.push(line);
            if done {
                break;
            }
        }
        let _ = tx.send(lines);
    });
    let lines = rx.recv_timeout(limit).ok();
    let timed_out = lines.is_none();
    let running = child.try_wait().ok().flatten().is_none();
    if running && (cfg!(unix) || timed_out) {
        let _ = signal_group(child.id(), ProcSignal::Kill);
    }
    let _ = child.wait();
    lines
}

/// How long a probe such as `--help` gets.
#[must_use]
pub const fn probe_limit() -> Duration {
    PROBE_LIMIT
}

/// Find an executable without invoking a shell. Include standard GUI-launch paths.
pub fn find_executable(program: &str) -> Option<PathBuf> {
    // Settings fields are typed by hand, so accept a leading `~/`.
    if let Some(rest) = program.strip_prefix("~/") {
        let base = directories::BaseDirs::new()?;
        let path = base.home_dir().join(rest);
        return is_executable_file(&path).then_some(path);
    }
    let paths: Vec<PathBuf> = std::env::split_paths(command_path()).collect();
    find_executable_in(program, &paths)
}
/// Folders where tools and agent CLIs usually are. An app that the desktop
/// starts does not have them on its PATH.
#[must_use]
pub fn install_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin", "/bin", "/usr/bin"]
        .map(PathBuf::from)
        .to_vec();
    if let Some(base) = directories::BaseDirs::new() {
        dirs.extend(
            [".local/bin", ".cargo/bin", ".opencode/bin", ".grok/bin"]
                .map(|p| base.home_dir().join(p)),
        );
    }
    dirs
}
/// Windows executable search stems for `program`: the name itself when it
/// already carries an extension, otherwise the name plus each `PATHEXT`
/// extension (`.exe`, `.bat`, ...). Plain `PATH` entries never include the
/// extension, so `nvim` must match `nvim.exe`.
#[cfg(windows)]
fn windows_candidate_names(program: &str) -> Vec<String> {
    if Path::new(program).extension().is_some() {
        return vec![program.to_owned()];
    }
    let extensions = std::env::var_os("PATHEXT")
        .map(|value| {
            std::env::split_paths(&value)
                .filter_map(|p| {
                    let ext = p.to_str()?.trim().to_owned();
                    (!ext.is_empty()).then_some(ext)
                })
                .collect::<Vec<_>>()
        })
        .filter(|exts| !exts.is_empty())
        .unwrap_or_else(|| {
            [".COM", ".EXE", ".BAT", ".CMD"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        });
    extensions
        .iter()
        .map(|ext| format!("{program}{ext}"))
        .collect()
}

/// `program` in `paths`, in order.
#[must_use]
pub fn find_executable_in(program: &str, paths: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates: Vec<PathBuf> = if program.contains('/') || program.contains('\\') {
        windows_candidate_names(program)
            .into_iter()
            .map(PathBuf::from)
            .collect()
    } else {
        paths
            .iter()
            .flat_map(|p| {
                windows_candidate_names(program)
                    .into_iter()
                    .map(|name| p.join(name))
            })
            .collect()
    };
    #[cfg(not(windows))]
    let candidates = if program.contains('/') {
        vec![PathBuf::from(program)]
    } else {
        paths.iter().map(|p| p.join(program)).collect()
    };
    candidates.into_iter().find(|p| is_executable_file(p))
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            m.is_file() && m.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            m.is_file()
        }
    })
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, text: &str) -> OsString {
        let path = dir.join("shell");
        std::fs::write(&path, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.into()
    }

    #[test]
    fn the_users_shell_gives_the_path_and_its_other_output_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        // A child that keeps the pipe open must not hold the runner.
        let shell = script(
            dir.path(),
            "echo PATH=/wrong; sleep 60 & export PATH=/agents/bin:/bin; eval \"$4\"",
        );
        let path = shell_path(&shell, PROBE_LIMIT).unwrap();
        assert_eq!(path, "/agents/bin:/bin");
        let merged = merge(Some(path), Some("/usr/bin:/bin".into()));
        let merged = merged.to_string_lossy();
        assert!(merged.starts_with("/agents/bin:/bin:/usr/bin:"), "{merged}");
        assert!(merged.contains("/.local/bin"), "{merged}");
    }

    #[test]
    fn a_shell_that_hangs_or_fails_gives_no_path() {
        let dir = tempfile::tempdir().unwrap();
        let hang = script(dir.path(), "sleep 60");
        assert_eq!(shell_path(&hang, Duration::from_millis(300)), None);
        assert_eq!(shell_path(OsStr::new("/no/shell"), PROBE_LIMIT), None);
        let fail = script(dir.path(), "exit 1");
        assert_eq!(shell_path(&fail, PROBE_LIMIT), None);
    }

    #[test]
    fn commands_get_the_merged_path() {
        let command = command("git");
        let path = command
            .get_envs()
            .find_map(|(key, value)| (key == "PATH").then_some(value?))
            .expect("PATH is set");
        let dirs: Vec<PathBuf> = std::env::split_paths(path).collect();
        assert!(
            dirs.iter().any(|dir| dir.ends_with(".local/bin")),
            "{dirs:?}"
        );
        assert!(
            dirs.iter().any(|dir| dir == Path::new("/opt/homebrew/bin")),
            "{dirs:?}"
        );
    }
}
