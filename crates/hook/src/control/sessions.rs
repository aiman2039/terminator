use super::{
    CreateArgs, NotifyArgs, SendArgs, SplitArgs,
    lookup::{Ctl, NewSession},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{io::Read, path::PathBuf};
use terminator_core::*;

impl Ctl {
    pub(super) fn create(&self, args: CreateArgs) -> Result<Value> {
        let CreateArgs {
            project: name,
            cwd,
            file,
            background,
        } = args;
        if !background {
            ui_control::rpc(&self.paths, ui_control::Request::Ping)?;
        }
        let s = self.create_session(NewSession {
            project: &Self::project(&self.state, &name)?,
            cwd,
            file,
        })?;
        if !background {
            ui_control::rpc(
                &self.paths,
                ui_control::Request::ShowSession {
                    session: s.id.clone(),
                    anchor: None,
                    split: None,
                    background: false,
                },
            )
            .with_context(|| {
                format!("Session {} is running, but its GUI attachment failed", s.id)
            })?;
        }
        Ok(serde_json::to_value(s)?)
    }
    pub(super) fn split(&self, args: SplitArgs) -> Result<Value> {
        let SplitArgs {
            session: sid,
            direction,
        } = args;
        ui_control::rpc(&self.paths, ui_control::Request::Ping)?;
        let origin = self.session(&sid)?;
        ensure!(origin.lifecycle.live(), "Origin session has ended");
        let s = self.create_session(NewSession {
            project: &Self::project(&self.state, &origin.project_id)?,
            cwd: Some(origin.cwd.clone()),
            file: None,
        })?;
        ui_control::rpc(
            &self.paths,
            ui_control::Request::ShowSession {
                session: s.id.clone(),
                anchor: Some(sid),
                split: Some(direction),
                background: false,
            },
        )
        .with_context(|| {
            format!(
                "Session {} is running, but its split could not be shown",
                s.id
            )
        })?;
        Ok(serde_json::to_value(s)?)
    }
    pub(super) fn focus(&self, session: String) -> Result<Value> {
        Ok(ui_control::rpc(
            &self.paths,
            ui_control::Request::Focus { session },
        )?)
    }
    pub(super) fn send(&self, args: SendArgs) -> Result<Value> {
        let SendArgs {
            session: sid,
            text,
            stdin,
            enter,
        } = args;
        ensure!(
            stdin ^ text.is_some(),
            "Supply either literal text or --stdin"
        );
        self.session(&sid)?;
        let bytes = Self::send_bytes(stdin, text)?;
        ensure!(bytes.len() <= 1024 * 1024, "Input exceeds 1 MiB");
        ensure!(
            !has_control_chars(&bytes),
            "Text must not contain line breaks or control characters; use --enter to press Enter"
        );
        if enter {
            self.type_and_enter(&sid, bytes)?;
        } else {
            self.attach_and_input(sid, bytes)?;
        }
        Ok(json!({"sent":true}))
    }
    /// Types `text`, then presses Enter in a second write. The shared core
    /// helper keeps the same input path for `ctl send` and swarm instructions.
    pub(super) fn type_and_enter(&self, sid: &str, text: Vec<u8>) -> Result<()> {
        terminator_core::type_and_enter_session(&self.paths, sid, &text)?;
        Ok(())
    }
    fn send_bytes(stdin: bool, text: Option<String>) -> Result<Vec<u8>> {
        if stdin {
            let mut bytes = Vec::new();
            std::io::stdin()
                .take(1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            return Ok(bytes);
        }
        Ok(text
            .context("Supply either literal text or --stdin")?
            .into_bytes())
    }
    pub(super) fn attach_and_input(&self, sid: String, bytes: Vec<u8>) -> Result<()> {
        terminator_core::attach_and_input(&self.paths, &sid, &bytes)?;
        Ok(())
    }
    pub(super) fn read(&self, session: String, screen: bool) -> Result<String> {
        if screen {
            self.capability(SCREEN_CAPABILITY)?;
        }
        let request = if screen {
            Request::Screen { session }
        } else {
            Request::History { session }
        };
        match rpc(&self.paths, request)?.checked()? {
            Response::Text(text) => Ok(text),
            _ => anyhow::bail!("No terminal text returned"),
        }
    }
    pub(super) fn open_file(&self, name: &str, path: PathBuf, text: bool) -> Result<Value> {
        Ok(ui_control::rpc(
            &self.paths,
            ui_control::Request::OpenFile {
                project: Self::project(&self.state, name)?.id.clone(),
                path: std::path::absolute(path)?,
                as_text: text,
            },
        )?)
    }
    pub(super) fn notify(&self, args: NotifyArgs) -> Result<Value> {
        let NotifyArgs {
            session,
            body,
            title,
        } = args;
        self.capability(TERMINAL_NOTICES_CAPABILITY)?;
        rpc(
            &self.paths,
            Request::TerminalNotify {
                session,
                title,
                body,
            },
        )?
        .checked()?;
        Ok(json!({"notified":true}))
    }
    pub(super) fn dismiss_notice(&self, id: String) -> Result<Value> {
        self.capability(TERMINAL_NOTICES_CAPABILITY)?;
        rpc(&self.paths, Request::DismissTerminalNotice { id })?.checked()?;
        Ok(json!({"dismissed":true}))
    }
    pub(super) fn metadata(&self, sid: &str, pr: bool) -> Result<Value> {
        let s = self.session(sid)?;
        Ok(serde_json::to_value(metadata::Cache::default().collect(
            &s.cwd,
            s.pid.map(|pid| (pid, s.created)),
            pr,
        ))?)
    }
    pub(super) fn ui_snapshot(&self) -> Result<Value> {
        Ok(ui_control::rpc(&self.paths, ui_control::Request::Snapshot)?)
    }
    pub(super) fn window(&self, action: String) -> Result<Value> {
        Ok(ui_control::rpc(
            &self.paths,
            ui_control::Request::Window { action },
        )?)
    }
}

/// True when typed text holds a character that a terminal can act on as a
/// key (CR, LF, ESC, Ctrl-C and the like). Tab is plain text. Enter comes
/// only from `--enter`, so a line break in the text must not run it.
fn has_control_chars(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes)
        .chars()
        .any(|c| c.is_control() && c != '\t')
}

#[cfg(test)]
mod tests {
    use super::has_control_chars;

    #[test]
    fn send_text_with_line_break_or_escape_is_refused() {
        for text in ["ls\r", "ls\nrm -rf x", "\x1b[201~", "a\x03", "\u{9b}"] {
            assert!(has_control_chars(text.as_bytes()), "{text:?}");
        }
        assert!(has_control_chars(b"ok\xff\n"));
    }

    #[test]
    fn send_plain_text_and_tabs_are_accepted() {
        for text in ["cargo test", "a\tb", "naïve ✓", ""] {
            assert!(!has_control_chars(text.as_bytes()), "{text:?}");
        }
    }
}
