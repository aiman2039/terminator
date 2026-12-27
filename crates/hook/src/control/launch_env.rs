//! What an agent needs from its environment when a runner starts it. A
//! runner that the app starts has the PATH of the desktop session, which
//! on macOS has none of the folders where agent CLIs are.
use anyhow::{Result, ensure};
use std::{borrow::Cow, ffi::OsStr};
use terminator_core::{
    command_lines, find_command,
    flow::job::{agent_program, headless_claude},
    probe_limit,
};

/// PATH for agents that run without a terminal. Read once for each runner.
pub(super) fn path() -> &'static OsStr {
    terminator_core::command_path()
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

fn find(program: &str) -> Option<std::path::PathBuf> {
    find_command(program)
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
        let mut help = terminator_core::command(program);
        help.arg("--help");
        command_lines(help, probe_limit(), |_| false)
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
mod tests {
    use super::*;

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
