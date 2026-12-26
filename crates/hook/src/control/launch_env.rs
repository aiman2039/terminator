//! What an agent needs from its environment when a runner starts it. A
//! runner that the app starts has the PATH of the desktop session, which
//! on macOS has none of the folders where agent CLIs are.
use anyhow::{Result, ensure};
use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    io::{BufRead, BufReader, IsTerminal},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{OnceLock, mpsc},
    time::Duration,
};
use terminator_core::{
    find_executable_in,
    flow::job::{agent_program, headless_claude},
    install_dirs,
    signals::{ProcSignal, signal_group},
};

/// Shell startup files and `--help` get this long.
const PROBE_LIMIT: Duration = Duration::from_secs(10);
const BEGIN: &str = "terminator-env-begin";
const END: &str = "terminator-env-end";

/// PATH for agents that run without a terminal. Read once for each runner.
pub(super) fn path() -> &'static OsStr {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(|| {
        // A runner in a terminal already has the user's PATH.
        let shell = (!std::io::stdin().is_terminal())
            .then(|| std::env::var_os("SHELL"))
            .flatten()
            .and_then(|shell| shell_path(&shell, PROBE_LIMIT));
        merge(shell, std::env::var_os("PATH"))
    })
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
fn shell_path(shell: &OsStr, limit: Duration) -> Option<OsString> {
    let mut command = Command::new(shell);
    command
        .args(["-l", "-i", "-c"])
        .arg(format!("echo {BEGIN}; /usr/bin/env; echo {END}"))
        .env("TERM", "dumb");
    let lines = output_lines(command, limit, |line| line == END)?;
    lines
        .iter()
        .skip_while(|line| *line != BEGIN)
        .find_map(|line| line.strip_prefix("PATH="))
        .filter(|path| !path.is_empty())
        .map(OsString::from)
}

/// Output lines of `command` until `last` or its end. The process and its
/// children are stopped then. `None` after `limit`.
fn output_lines(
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
        for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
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
    let _ = signal_group(child.id(), ProcSignal::Kill);
    let _ = child.wait();
    lines
}

/// Refuses a background command whose program is not on [`path`]. A
/// terminal command can be an alias or a function, so it is not checked.
pub(super) fn check_background_program(command: &str) -> Result<()> {
    if headless_claude(command, true).is_none() {
        return Ok(());
    }
    let Some((_, program)) = agent_program(command) else {
        return Ok(());
    };
    ensure!(
        find(&program).is_some(),
        "Cannot find {program}. Install it, or use its full path as a custom command."
    );
    Ok(())
}

fn find(program: &str) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = std::env::split_paths(path()).collect();
    find_executable_in(program, &dirs)
}

/// `command` with a private OpenCode server. OpenCode 2 runs plugins in one
/// background server for all terminals, so the hooks of an agent would
/// report the terminal that started the server first.
pub(super) fn own_server(command: &str) -> Cow<'_, str> {
    let unchanged = Cow::Borrowed(command);
    let Some(("opencode", program)) = agent_program(command) else {
        return unchanged;
    };
    if command.contains("--standalone") || command.contains("--server") {
        return unchanged;
    }
    let has_flag = find(&program).is_some_and(|program| {
        let mut help = Command::new(program);
        help.arg("--help").env("PATH", path());
        output_lines(help, PROBE_LIMIT, |_| false)
            .is_some_and(|lines| lines.iter().any(|line| line.contains("--standalone")))
    });
    if has_flag {
        with_own_server(command, &program)
    } else {
        unchanged
    }
}

/// A quoted program stays as it is.
fn with_own_server<'a>(command: &'a str, program: &str) -> Cow<'a, str> {
    match command.trim().strip_prefix(program) {
        Some(rest) => Cow::Owned(format!("{program} --standalone{rest}")),
        None => Cow::Borrowed(command),
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &std::path::Path, text: &str) -> OsString {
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
    fn a_missing_background_program_stops_the_start() {
        let error = check_background_program("/no/such/claude --model opus").unwrap_err();
        assert!(error.to_string().contains("/no/such/claude"), "{error}");
        // Terminal commands run in the user's own shell.
        check_background_program("no-such-agent").unwrap();
        check_background_program("cd app && claude").unwrap();
    }

    #[test]
    fn the_server_flag_goes_before_the_opencode_screen() {
        assert_eq!(
            with_own_server("opencode mini --model a/b", "opencode"),
            "opencode --standalone mini --model a/b"
        );
        assert_eq!(own_server("opencode --standalone"), "opencode --standalone");
        assert_eq!(own_server("codex"), "codex");
    }
}
