//! Command dialer: an administrator-supplied helper that bridges stdin/stdout
//! to the relay. It gets only `HOST PORT` in argv; no secrets.
use anyhow::{Context, Result};
use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::super::stream::{Conn, Io};
use super::validate_command;

const CHILD_CHUNK: usize = 16 * 1024;
const CHILD_QUEUE: usize = 64;

pub(super) fn connect(program: &str, host: &str, port: u16, timeout: Duration) -> Result<Io> {
    validate_command(program)?;
    let mut child = Command::new(program)
        .arg(host)
        .arg(port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("Cannot start dialer command {program}"))?;
    let stdin = child.stdin.take().context("Dialer command has no stdin")?;
    let stdout = child
        .stdout
        .take()
        .context("Dialer command has no stdout")?;
    let child = Arc::new(Mutex::new(child));
    let disarmed = Arc::new(AtomicBool::new(false));
    {
        let child = Arc::clone(&child);
        let disarmed = Arc::clone(&disarmed);
        let _ = thread::Builder::new()
            .name("relay-dialer-watchdog".into())
            .spawn(move || {
                thread::sleep(timeout);
                if disarmed.load(Ordering::Acquire) {
                    return;
                }
                if let Ok(mut child) = child.lock() {
                    let _ = child.kill();
                }
            });
    }
    Ok(Io::new(ChildIo::new(child, disarmed, stdin, stdout)))
}

/// The command dialer's stdin/stdout behind bounded non-blocking channels.
struct ChildIo {
    child: Arc<Mutex<Child>>,
    disarmed: Arc<AtomicBool>,
    stdin: Option<SyncSender<Vec<u8>>>,
    stdout: Option<Receiver<Vec<u8>>>,
    pending: Vec<u8>,
    read_timeout_ms: AtomicU64,
    reader: Option<JoinHandle<()>>,
    writer: Option<JoinHandle<()>>,
}

impl ChildIo {
    fn new(
        child: Arc<Mutex<Child>>,
        disarmed: Arc<AtomicBool>,
        mut stdin: std::process::ChildStdin,
        mut stdout: std::process::ChildStdout,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(CHILD_QUEUE);
        let (out_tx, out_rx) = mpsc::sync_channel::<Vec<u8>>(CHILD_QUEUE);
        let reader = thread::Builder::new()
            .name("relay-dialer-read".into())
            .spawn(move || {
                let mut buf = [0u8; CHILD_CHUNK];
                loop {
                    match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let Some(part) = buf.get(..n) else {
                                break;
                            };
                            if out_tx.send(part.to_vec()).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .ok();
        let writer = thread::Builder::new()
            .name("relay-dialer-write".into())
            .spawn(move || {
                while let Ok(chunk) = rx.recv() {
                    if stdin.write_all(&chunk).is_err() || stdin.flush().is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self {
            child,
            disarmed,
            stdin: Some(tx),
            stdout: Some(out_rx),
            pending: Vec::new(),
            read_timeout_ms: AtomicU64::new(u64::MAX),
            reader,
            writer,
        }
    }

    fn take_pending(&mut self, buf: &mut [u8]) -> usize {
        let n = self.pending.len().min(buf.len());
        if n > 0 {
            if let (Some(dst), Some(src)) = (buf.get_mut(..n), self.pending.get(..n)) {
                dst.copy_from_slice(src);
            }
            self.pending.drain(..n);
        }
        n
    }
}

impl Read for ChildIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if !self.pending.is_empty() {
            return Ok(self.take_pending(buf));
        }
        let timeout_ms = self.read_timeout_ms.load(Ordering::Acquire);
        let Some(stdout) = self.stdout.as_ref() else {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        };
        let chunk = if timeout_ms == u64::MAX {
            stdout
                .recv()
                .map_err(|_| io::Error::from(io::ErrorKind::UnexpectedEof))?
        } else {
            match stdout.recv_timeout(Duration::from_millis(timeout_ms)) {
                Ok(chunk) => chunk,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "dialer read timeout",
                    ));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
                }
            }
        };
        if chunk.is_empty() {
            return Ok(0);
        }
        let take = chunk.len().min(buf.len());
        if let (Some(dst), Some(src)) = (buf.get_mut(..take), chunk.get(..take)) {
            dst.copy_from_slice(src);
        }
        if take < chunk.len()
            && let Some(rest) = chunk.get(take..)
        {
            self.pending.extend_from_slice(rest);
        }
        Ok(take)
    }
}

impl Write for ChildIo {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(tx) = self.stdin.as_ref() else {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        };
        match tx.try_send(buf.to_vec()) {
            Ok(()) => Ok(buf.len()),
            Err(TrySendError::Full(_)) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            Err(TrySendError::Disconnected(_)) => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Conn for ChildIo {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        let millis = match timeout {
            None => u64::MAX,
            Some(duration) => duration.as_millis().try_into().unwrap_or(u64::MAX),
        };
        self.read_timeout_ms.store(millis, Ordering::Release);
        Ok(())
    }

    fn connected(&self) {
        self.disarmed.store(true, Ordering::Release);
    }
}

impl Drop for ChildIo {
    fn drop(&mut self) {
        self.disarmed.store(true, Ordering::Release);
        self.stdin.take();
        self.stdout.take();
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
