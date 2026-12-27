use anyhow::{Context, Result};
use portable_pty::CommandBuilder;
use std::{ffi::OsString, path::Path};
use terminator_core::*;

pub struct PrepareInput<'a> {
    pub paths: &'a Paths,
    pub sid: &'a str,
    pub settings: &'a Settings,
    pub file: &'a Path,
    pub line: Option<u32>,
    pub column: Option<u32>,
}
pub fn prepare(input: PrepareInput<'_>) -> Result<CommandBuilder> {
    let PrepareInput {
        paths,
        sid,
        settings,
        file,
        line,
        column,
    } = input;
    let editor = find_executable(&settings.editor_program).context(
        "Editor executable not found; install Neovim or select another editor in Settings",
    )?;
    let mut command = CommandBuilder::new(&editor);
    command.env("PATH", command_path());
    if settings.editor_mode == EditorMode::Embedded {
        command.arg("--listen");
        command.arg(transport::nvim_listen_arg(&paths.editor_socket(sid)));
        let script = paths.data.join("editor.lua");
        atomic_write(&script, include_bytes!("editor.lua"))?;
        command.args([
            "-c",
            &format!(
                "lua dofile({})",
                serde_json::to_string(&script.to_string_lossy())?
            ),
        ]);
        command.args([
            "--cmd",
            "set autoread",
            "-c",
            "autocmd FocusGained,BufEnter,CursorHold * checktime",
        ]);
        if settings.spell_check {
            // File buffers only; `z=` lists fixes, `zg` adds a word.
            command.args([
                "-c",
                "autocmd BufWinEnter * if &buftype ==# '' | setlocal spell | endif",
                "-c",
                "setlocal spell",
            ]);
        }
        command.args(vim_position(line, column));
        command.arg("--");
        command.arg(file);
    } else {
        command.args(terminal_args(TerminalArgsInput {
            editor: &editor,
            file,
            line,
            column,
        }));
    }
    Ok(command)
}
fn vim_position(line: Option<u32>, column: Option<u32>) -> Vec<OsString> {
    line.map(|line| match column {
        Some(column) => format!("+call cursor({},{})", line.max(1), column.max(1)),
        None => format!("+{}", line.max(1)),
    })
    .into_iter()
    .map(OsString::from)
    .collect()
}
struct TerminalArgsInput<'a> {
    editor: &'a Path,
    file: &'a Path,
    line: Option<u32>,
    column: Option<u32>,
}

fn terminal_args(input: TerminalArgsInput<'_>) -> Vec<OsString> {
    let TerminalArgsInput {
        editor,
        file,
        line,
        column,
    } = input;
    let name = editor
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut args = match name {
        "nvim" | "vim" => vim_position(line, column),
        // +line also works with macOS's nano (Pico), whose column syntax differs.
        "vi" | "nano" | "pico" => line
            .map(|n| format!("+{}", n.max(1)))
            .into_iter()
            .map(OsString::from)
            .collect(),
        "emacs" | "emacsclient" => line
            .map(|n| format!("+{}:{}", n.max(1), column.unwrap_or(1).saturating_sub(1)))
            .into_iter()
            .map(OsString::from)
            .collect(),
        // Custom terminal editors receive only the absolute file operand.
        _ => vec![],
    };
    args.push(file.as_os_str().into());
    args
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_neovim_turns_spell_on_only_when_asked() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = Paths::at(dir.path().into());
        let spelled = |spell_check| {
            let settings = Settings {
                // Any existing executable; `/bin/sh` is missing on Windows.
                editor_program: std::env::current_exe()
                    .expect("test executable")
                    .to_string_lossy()
                    .into_owned(),
                editor_mode: EditorMode::Embedded,
                spell_check,
                ..Settings::default()
            };
            let command = prepare(PrepareInput {
                paths: &paths,
                sid: "s1",
                settings: &settings,
                file: Path::new("/tmp/notes.md"),
                line: None,
                column: None,
            })
            .expect("prepare");
            command
                .get_argv()
                .iter()
                .any(|arg| arg.to_string_lossy() == "setlocal spell")
        };
        assert!(spelled(true));
        assert!(!spelled(false));
    }
    #[test]
    fn terminal_editors_receive_supported_positions_and_a_literal_file() {
        let file = Path::new("/tmp/space - file.rs");
        for (program, prefix) in [
            ("nano", vec!["+12"]),
            ("pico", vec!["+12"]),
            ("vim", vec!["+call cursor(12,3)"]),
            ("vi", vec!["+12"]),
            ("emacs", vec!["+12:2"]),
            ("custom-editor", vec![]),
        ] {
            let mut expected: Vec<OsString> = prefix.into_iter().map(OsString::from).collect();
            expected.push(file.into());
            assert_eq!(
                terminal_args(TerminalArgsInput {
                    editor: Path::new(program),
                    file,
                    line: Some(12),
                    column: Some(3)
                }),
                expected
            );
            assert_eq!(
                terminal_args(TerminalArgsInput {
                    editor: Path::new(program),
                    file,
                    line: None,
                    column: None
                }),
                vec![file.as_os_str()]
            );
        }
    }
}
