//! The isolated daemon, its sessions and fake agents. A fake agent is an
//! `awk` process (not a shell, so the hook helper takes it as the agent
//! parent) that sends one fixture hook payload through `terminator-hook
//! event claude`, then runs `cat -uv` on a raw terminal so each key the
//! daemon types shows on the screen (`1`, `^[` for Esc, `^M` for Enter).
//! Payloads and conversation files live in the temp folder; `HOME` and
//! `CODEX_HOME` point there, so `~/.claude` and `~/.codex` are never read.
use super::deadline;
use crate::harness::{Harness, bin, id, output};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use terminator_core::remote_relay::DEV_LOOPBACK_ENV;

pub struct Daemon {
    pub h: Harness,
    pub project: Value,
    pub home: PathBuf,
    count: usize,
    /// Fake agent scripts and their hook stderr; kept after a failed run.
    work: PathBuf,
}

impl Daemon {
    pub fn start(parent: &Path) -> Result<Self> {
        let mut h = Harness::unstarted(parent, None, false)?;
        let home = h.root.join("home");
        std::fs::create_dir_all(home.join(".claude/projects"))?;
        std::fs::create_dir_all(home.join(".codex/sessions"))?;
        let set = |h: &mut Harness, key: &str, value: &Path| {
            h.env
                .insert(key.into(), value.to_string_lossy().into_owned());
        };
        set(&mut h, "HOME", &home);
        set(&mut h, "CODEX_HOME", &home.join(".codex"));
        h.env.insert(DEV_LOOPBACK_ENV.into(), "1".into());
        h.start()?;
        h.setup()?;
        let project = h.project("phone")?;
        Ok(Self {
            h,
            project,
            home,
            count: 0,
            work: parent.to_path_buf(),
        })
    }

    pub fn project_path(&self) -> Result<PathBuf> {
        Ok(self
            .project
            .get("path")
            .and_then(Value::as_str)
            .context("project path")?
            .into())
    }

    /// Settings → iPhone: relay on with `url`, terminal access `terminal`.
    /// Peek needs the notice text switch.
    pub fn relay_settings(&self, url: &str, terminal: bool) -> Result<()> {
        self.h.update_settings(|settings| {
            settings.insert(
                "remote_relay".into(),
                json!({"enabled": true, "relay_url": url, "include_text": true, "terminal": terminal}),
            );
        })
    }

    /// `Request::RemoteRelay(control)`; the reply.
    pub fn relay(&self, control: Value) -> Result<Value> {
        let reply = self.h.rpc(json!({ "RemoteRelay": control }))?;
        reply
            .get("RemoteRelay")
            .cloned()
            .ok_or_else(|| anyhow!("relay control failed: {reply}"))
    }

    pub fn status(&self) -> Result<Value> {
        self.relay(json!("Status"))?
            .get("status")
            .cloned()
            .context("relay status")
    }

    /// Waits until the relay status matches.
    pub fn wait_status(&self, what: &str, check: impl Fn(&Value) -> bool) -> Result<Value> {
        let until = deadline(Duration::from_secs(20));
        loop {
            let status = self.status()?;
            if check(&status) {
                return Ok(status);
            }
            if Instant::now() >= until {
                bail!("relay status never reached {what}: {status}");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn shell(&self) -> Result<String> {
        Ok(id(&self.h.shell(&self.project)?).to_owned())
    }

    /// `terminator-hook ctl send SID TEXT [--enter]`.
    pub fn send(&self, sid: &str, text: &str, enter: bool) -> Result<()> {
        let mut command = self.h.command("terminator-hook");
        command.args(["ctl", "send", sid, text]);
        if enter {
            command.arg("--enter");
        }
        output(command)?;
        Ok(())
    }

    /// The visible screen text (`Request::Screen`).
    pub fn screen(&self, sid: &str) -> Result<String> {
        let reply = self.h.rpc(json!({"Screen": {"session": sid}}))?;
        Ok(reply
            .get("Text")
            .and_then(Value::as_str)
            .context("screen text")?
            .to_owned())
    }

    /// Waits until `check` holds for the screen of `sid`.
    pub fn wait_screen(
        &self,
        sid: &str,
        what: &str,
        check: impl Fn(&str) -> bool,
    ) -> Result<String> {
        let until = deadline(Duration::from_secs(10));
        loop {
            let screen = self.screen(sid)?;
            if check(&screen) {
                return Ok(screen);
            }
            if Instant::now() >= until {
                bail!("screen of {sid} never showed {what}:\n{screen}");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A new shell whose fake Claude Code agent sends `payload` as one hook
    /// event, then echoes keys. Returns the session once the shell shows
    /// the `READY` marker printed after the hook.
    pub fn agent(&mut self, payload: &Value) -> Result<String> {
        self.count = self.count.saturating_add(1);
        let sid = self.shell()?;
        let dir = self.work.join(format!("agent-{}", self.count));
        std::fs::create_dir_all(&dir)?;
        let payload_file = dir.join("payload.json");
        std::fs::write(&payload_file, serde_json::to_vec(payload)?)?;
        let hook = bin().join("terminator-hook");
        let script = dir.join("agent.awk");
        std::fs::write(
            &script,
            format!(
                "BEGIN {{ system(\"'{}' event claude < '{}' 2> '{}'\"); print \"READY\"; fflush(); system(\"stty raw -echo; cat -uv\") }}\n",
                hook.display(),
                payload_file.display(),
                dir.join("hook.err").display()
            ),
        )?;
        self.wait_screen(&sid, "a prompt", |s| s.contains('$'))?;
        self.send(&sid, &format!("awk -f '{}'", script.display()), true)?;
        self.wait_screen(&sid, "READY", |s| s.contains("READY"))?;
        Ok(sid)
    }

    /// The newest notice of `sid` in the daemon state, once it has `state`.
    pub fn wait_notice(&self, sid: &str, state: &str) -> Result<String> {
        let snapshot = self.h.wait(|s| notice_of(s, sid, state).is_some(), 10)?;
        notice_of(&snapshot, sid, state).context("notice")
    }

    /// Writes a Claude Code conversation file for `conversation` under the
    /// fixture HOME, named by the project folder.
    pub fn transcript(&self, conversation: &str) -> Result<()> {
        let folder = self.project_path()?;
        let name =
            terminator_core::agents::conversations::claude_dir_name(&folder.to_string_lossy());
        let dir = self.home.join(".claude/projects").join(name);
        std::fs::create_dir_all(&dir)?;
        let lines = [
            json!({"type":"user","sessionId":conversation,"cwd":folder,"message":{"role":"user","content":"CHAT_FIXTURE_QUESTION"}}),
            json!({"type":"assistant","sessionId":conversation,"cwd":folder,"message":{"role":"assistant","content":[{"type":"text","text":"CHAT_FIXTURE_ANSWER"}]}}),
        ];
        // Every record ends with a line end, as the CLI writes them: the
        // reader waits for the end of a line.
        let text: String = lines
            .iter()
            .flat_map(|l| [l.to_string(), "\n".into()])
            .collect();
        std::fs::write(dir.join(format!("{conversation}.jsonl")), text)?;
        Ok(())
    }
}

/// A Claude Code hook payload.
pub fn claude_payload(event: &str, conversation: &str, cwd: &Path, tool: Option<&str>) -> Value {
    match tool {
        Some(command) => json!({
            "hook_event_name": event,
            "session_id": conversation,
            "cwd": cwd,
            "transcript_path": "",
            "tool_name": "Bash",
            "tool_input": {"command": command},
        }),
        None => json!({
            "hook_event_name": event,
            "session_id": conversation,
            "cwd": cwd,
            "transcript_path": "",
        }),
    }
}

fn notice_of(state: &Value, sid: &str, wanted: &str) -> Option<String> {
    state["notifications"]
        .as_array()?
        .iter()
        .filter(|n| n["session_id"] == sid && n["state"] == wanted)
        .max_by_key(|n| n["created"].as_u64().unwrap_or(0))
        .and_then(|n| n["id"].as_str().map(str::to_owned))
}
