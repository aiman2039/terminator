use super::{Harness, id, output, sessions};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use terminator_core::{Paths, transport};

impl Harness {
    /// Wait for the editor RPC socket, replace line 1 with `line` over RPC,
    /// and confirm the buffer is marked modified.
    #[track_caller]
    pub fn dirty_editor(&self, editor: &Value, line: &str, seconds: u64) -> Result<()> {
        self.wait(
            |_| {
                self.rpc(json!({"EditorStatus":{"session":id(editor)}}))
                    .is_ok()
            },
            seconds,
        )?;
        let socket = Paths::at(self.root.clone()).editor_socket(id(editor));
        let escaped = line.replace('\'', "''");
        let mut command = std::process::Command::new("nvim");
        command
            .envs(&self.env)
            .arg("--server")
            .arg(transport::nvim_listen_arg(&socket))
            .args(["--remote-expr", &format!("setline(1, '{escaped}')")]);
        let out = output(command)?;
        ensure!(
            String::from_utf8_lossy(&out).trim() == "0",
            "setline failed: {}",
            String::from_utf8_lossy(&out)
        );
        self.wait(
            |_| {
                self.rpc(json!({"EditorStatus":{"session":id(editor)}}))
                    .is_ok_and(|status| status.get("Text").is_some_and(|text| text == "1"))
            },
            seconds,
        )?;
        Ok(())
    }
    /// Wait up to `seconds` for a running editor (labelled `label` when given),
    /// wait for its RPC endpoint, replace line 1 with `line` over RPC, then
    /// confirm the modified buffer.
    #[track_caller]
    pub fn type_into_running_editor(
        &self,
        label: Option<&str>,
        line: &str,
        seconds: u64,
    ) -> Result<()> {
        let running = |s: &Value| {
            s["kind"] == "editor"
                && s["lifecycle"] == "running"
                && label.is_none_or(|label| s["label"] == label)
        };
        let state = self.wait(|st| sessions(st).iter().any(running), seconds)?;
        let editor = sessions(&state).iter().find(|s| running(s)).unwrap();
        self.dirty_editor(editor, line, seconds)
    }
}
