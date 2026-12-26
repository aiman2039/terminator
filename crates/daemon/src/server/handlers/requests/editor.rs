use anyhow::{Context, Result, ensure};
#[cfg(unix)]
use serde::Deserialize;
use std::time::Duration;
#[cfg(unix)]
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Instant,
};
use terminator_core::*;

use super::super::super::shared::{Shared, relock};
use super::Outcome;

#[cfg(unix)]
const RESPONSE_LIMIT: usize = 64 * 1024;

impl Shared {
    pub(super) fn on_editor_save(&self, session: &str) -> Result<Outcome> {
        self.editor_rpc(session, "execute('wall')")
            .map(Outcome::Reply)
    }

    pub(super) fn on_editor_compare(&self, session: &str) -> Result<Outcome> {
        self.editor_rpc(session, "execute('TerminatorCompareDisk')")
            .map(Outcome::Reply)
    }

    pub(super) fn on_editor_status(&self, session: &str) -> Result<Outcome> {
        self.editor_rpc(
            session,
            "string(len(filter(getbufinfo(), 'v:val.changed')))",
        )
        .map(Outcome::Reply)
    }

    fn editor_rpc(&self, sid: &str, expression: &str) -> Result<Response> {
        let state = relock(&self.state);
        if let Some(remote) = state
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .and_then(|s| s.remote.clone())
        {
            drop(state);
            return Ok(Response::Text(String::from_utf8(
                crate::remote::terminal::editor_rpc(
                    &remote,
                    self.ssh_control(&remote.ssh).as_deref(),
                    expression,
                )?,
            )?));
        }

        let timeout = Duration::from_secs(state.settings.editor_close_timeout_secs.max(2));
        #[cfg(not(unix))]
        let program = if state.sessions.iter().any(|s| s.id == sid && s.review) {
            "nvim".to_owned()
        } else {
            state.settings.editor_program.clone()
        };
        drop(state);

        let socket = self.paths.editor_socket(sid);
        #[cfg(unix)]
        {
            ensure!(socket.exists(), "Embedded editor RPC unavailable");
            let value = nvim_eval_unix(&socket, expression, timeout)?;
            let text = match value {
                serde_json::Value::String(text) => text,
                other => other.to_string(),
            };
            Ok(Response::Text(text.trim().into()))
        }
        #[cfg(not(unix))]
        {
            // Neovim listens on a named pipe on Windows, so the socket path has
            // no filesystem record there; the `--server` address must match the
            // `--listen` address from `editor::prepare` on every platform.
            let server = transport::nvim_listen_arg(&socket);
            let editor = find_executable(&program).context("Editor executable not found")?;
            let mut command = std::process::Command::new(editor);
            command
                .args(["--server"])
                .arg(server)
                .args(["--remote-expr", expression]);
            let out = bounded_output(command, timeout)?;
            ensure!(
                out.status.success(),
                "Editor request failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            Ok(Response::Text(
                String::from_utf8_lossy(&out.stdout).trim().into(),
            ))
        }
    }
}

#[cfg(unix)]
fn nvim_eval_unix(path: &Path, expression: &str, timeout: Duration) -> Result<serde_json::Value> {
    let deadline = Instant::now()
        .checked_add(timeout)
        .context("Editor RPC deadline overflow")?;
    let mut stream = UnixStream::connect(path).context("Connect to editor RPC")?;
    stream.set_write_timeout(Some(remaining(deadline)?))?;
    let request = rmp_serde::to_vec(&(0u64, 1u64, "nvim_eval", [expression]))?;
    stream.write_all(&request)?;
    let reader = Limited {
        stream: &stream,
        deadline,
        remaining: RESPONSE_LIMIT,
    };
    let mut decoder = rmp_serde::Deserializer::new(reader);
    decoder.set_max_depth(32);
    let mut response =
        serde_json::Value::deserialize(&mut decoder).context("Read editor RPC response")?;
    let parts = response.as_array().context("Invalid editor RPC response")?;
    ensure!(
        parts.len() == 4
            && parts.first().is_some_and(|part| *part == 1)
            && parts.get(1).is_some_and(|part| *part == 1),
        "Unexpected editor RPC response identity"
    );
    let err = parts.get(2).context("Editor RPC response missing error")?;
    ensure!(err.is_null(), "Editor request failed: {err}");
    response
        .as_array_mut()
        .context("Invalid editor RPC response")?
        .pop()
        .context("Editor RPC response missing result")
}

#[cfg(unix)]
fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Editor RPC timed out"))
}

#[cfg(unix)]
struct Limited<'a> {
    stream: &'a UnixStream,
    deadline: Instant,
    remaining: usize,
}

#[cfg(unix)]
impl Read for Limited<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Editor RPC response exceeds limit",
            ));
        }
        loop {
            let cap = u128::try_from(i32::MAX).unwrap_or(1);
            let wait = i32::try_from(remaining(self.deadline)?.as_millis().clamp(1, cap))
                .unwrap_or(i32::MAX);
            let timeout = rustix::event::Timespec::try_from(Duration::from_millis(
                u64::try_from(wait).unwrap_or(0),
            ))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
            let mut descriptor = [rustix::event::PollFd::new(
                &self.stream,
                rustix::event::PollFlags::IN,
            )];
            match rustix::event::poll(&mut descriptor, Some(&timeout)) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Editor RPC timed out",
                    ));
                }
                Ok(_) => break,
                Err(rustix::io::Errno::INTR) => continue,
                Err(error) => return Err(error.into()),
            }
        }
        let limit = bytes.len().min(self.remaining);
        let Some(buf) = bytes.get_mut(..limit) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Editor RPC read buffer is short",
            ));
        };
        let read = self.stream.read(buf)?;
        self.remaining = self.remaining.checked_sub(read).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Editor RPC read exceeded limit")
        })?;
        Ok(read)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn nvim_eval_unix_reads_msgpack_reply_and_enforces_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nvim.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let req: serde_json::Value = rmp_serde::from_read(&mut peer).unwrap();
            assert_eq!(req[2], "nvim_eval");
            assert_eq!(req[3][0], "execute('wall')");
            let reply = rmp_serde::to_vec(&(1u64, 1u64, serde_json::Value::Null, "")).unwrap();
            peer.write_all(&reply).unwrap();

            let (mut slow, _) = listener.accept().unwrap();
            let _: serde_json::Value = rmp_serde::from_read(&mut slow).unwrap();
            std::thread::sleep(Duration::from_millis(150));
        });

        let ok = nvim_eval_unix(&path, "execute('wall')", Duration::from_secs(1)).unwrap();
        assert_eq!(ok, serde_json::Value::String(String::new()));

        let err = nvim_eval_unix(&path, "execute('wall')", Duration::from_millis(40)).unwrap_err();
        assert!(format!("{err:#}").contains("timed out"), "{err:#}");
        server.join().unwrap();
    }
}
