//! A local relay for the test: `wrangler dev` in `relay/`, local mode only
//! (no Cloudflare account, no deploy), fresh Durable Object state in the
//! scratch folder, no APNs secrets (pushes get `push_failed`).
use super::deadline;
use crate::harness::root;
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Relay {
    child: Child,
    pub port: u16,
    pub log: PathBuf,
}

/// A port nobody listens on now.
pub fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

impl Relay {
    pub fn start(scratch: &Path) -> Result<Self> {
        let dir = root().join("relay");
        let wrangler = dir.join("node_modules/.bin/wrangler");
        ensure!(
            wrangler.is_file(),
            "Run `npm ci` in {} first (wrangler is missing)",
            dir.display()
        );
        // Secrets for `wrangler dev` come only from these files: refuse to
        // run with them so no real APNs key is ever used by the test.
        for secrets in [".dev.vars", ".env"] {
            ensure!(
                !dir.join(secrets).exists(),
                "relay/{secrets} exists; the test runs only without local secrets"
            );
        }
        let port = free_port()?;
        let inspector = free_port()?;
        let state = scratch.join("relay-state");
        let log = scratch.join("relay.log");
        let out = std::fs::File::create(&log)?;
        let mut command = Command::new(&wrangler);
        command
            .current_dir(&dir)
            .args(["dev", "--local", "--ip", "127.0.0.1", "--port"])
            .arg(port.to_string())
            .arg("--inspector-port")
            .arg(inspector.to_string())
            .arg("--persist-to")
            .arg(&state)
            .args([
                "--show-interactive-dev-session=false",
                "--log-level",
                "warn",
            ])
            .env("WRANGLER_SEND_METRICS", "false")
            .env("CI", "1")
            .env_remove("APNS_KEY_P8")
            .env_remove("APNS_KEY_ID")
            .env_remove("APNS_TEAM_ID")
            .env_remove("APNS_TOPIC")
            .env_remove("CLOUDFLARE_API_TOKEN")
            .env_remove("CLOUDFLARE_ACCOUNT_ID")
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out)
            // Own process group: Drop stops wrangler and its workerd children.
            .process_group(0);
        let child = command.spawn().context("start wrangler dev")?;
        let mut relay = Self { child, port, log };
        relay.wait_ready()?;
        Ok(relay)
    }

    /// `ws://127.0.0.1:PORT`.
    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn wait_ready(&mut self) -> Result<()> {
        let end = deadline(Duration::from_mins(2));
        while Instant::now() < end {
            if let Some(status) = self.child.try_wait()? {
                bail!(
                    "wrangler dev exited ({status}): {}",
                    std::fs::read_to_string(&self.log).unwrap_or_default()
                );
            }
            if self.probe().is_ok_and(|text| text.contains("not found")) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        bail!(
            "wrangler dev did not answer: {}",
            std::fs::read_to_string(&self.log).unwrap_or_default()
        )
    }

    /// `GET /` answers 404 "not found" once the Worker runs.
    fn probe(&self) -> Result<String> {
        let mut tcp = TcpStream::connect(("127.0.0.1", self.port))?;
        tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
        tcp.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
        let mut text = String::new();
        tcp.read_to_string(&mut text)?;
        Ok(text)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let Ok(pid) = i32::try_from(self.child.id()) else {
            return;
        };
        let Some(group) = rustix::process::Pid::from_raw(pid) else {
            return;
        };
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::TERM);
        let end = deadline(Duration::from_secs(5));
        while Instant::now() < end && self.child.try_wait().ok().flatten().is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        // workerd may outlive wrangler for a moment: end the whole group.
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        let _ = self.child.wait();
    }
}
