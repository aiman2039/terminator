//! Command dialer: an administrator-supplied helper that bridges stdin/stdout
//! to the relay. It gets only `HOST PORT` in argv; no secrets. The helper runs
//! in its own process group; teardown kills the group and joins threads with a
//! bounded wait so a hung helper can never stall the daemon.
use anyhow::{Context, Result};
use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use terminator_core::signals::{ProcSignal, signal_group};

use super::super::stream::{Conn, Io};
use super::validate_command;

const CHILD_CHUNK: usize = 16 * 1024;
const CHILD_QUEUE: usize = 64;
const JOIN_TIMEOUT: Duration = Duration::from_millis(250);
const REAP_TIMEOUT: Duration = Duration::from_millis(500);

pub(super) fn connect(program: &str, host: &str, port: u16, timeout: Duration) -> Result<Io> {
    Ok(Io::new(spawn(program, host, port, timeout)?))
}

fn spawn(program: &str, host: &str, port: u16, timeout: Duration) -> Result<ChildIo> {
    validate_command(program)?;
    let mut command = Command::new(program);
    command
        .arg(host)
        .arg(port.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("Cannot start dialer command {program}"))?;
    let group = child.id();
    let stdin = child.stdin.take().context("Dialer command has no stdin")?;
    let stdout = child
        .stdout
        .take()
        .context("Dialer command has no stdout")?;
    let child = Arc::new(Mutex::new(child));
    let armed = Arc::new(AtomicBool::new(true));
    let (watch_tx, watch_rx) = mpsc::sync_channel::<()>(1);
    let watchdog = {
        let child = Arc::clone(&child);
        let armed = Arc::clone(&armed);
        WorkerThread::spawn("relay-dialer-watchdog".into(), move || {
            match watch_rx.recv_timeout(timeout) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => {}
                Err(RecvTimeoutError::Timeout) => {
                    if armed.swap(false, Ordering::AcqRel) {
                        kill_tree(&child, Some(group));
                    }
                }
            }
        })
    };
    Ok(ChildIo::new(ChildParts {
        child,
        group: Some(group),
        watch: watch_tx,
        watchdog,
        armed,
        stdin,
        stdout,
    }))
}

struct ChildParts {
    child: Arc<Mutex<Child>>,
    group: Option<u32>,
    watch: SyncSender<()>,
    watchdog: Option<WorkerThread>,
    armed: Arc<AtomicBool>,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

/// Kills the helper and its whole process tree. Unix kills the process
/// group; Windows calls `signal_group`, which runs `taskkill /T /F`.
fn kill_tree(child: &Arc<Mutex<Child>>, group: Option<u32>) {
    if let Some(group) = group {
        let _ = signal_group(group, ProcSignal::Kill);
    }
    if let Ok(mut child) = child.lock() {
        let _ = child.kill();
    }
}

/// Waits up to `timeout` for the killed helper to exit and reaps it. If it
/// is still alive, a detached reaper waits for it so no zombie is left.
fn wait_or_reap(child: Arc<Mutex<Child>>, timeout: Duration) {
    let deadline = Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(Instant::now);
    let mut reaped = false;
    {
        let Ok(mut child) = child.lock() else {
            return;
        };
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => {
                    reaped = true;
                    break;
                }
                Ok(None) => {}
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    if reaped {
        return;
    }
    if let Ok(mutex) = Arc::try_unwrap(child)
        && let Ok(mut child) = mutex.into_inner()
    {
        let _ = thread::Builder::new()
            .name("relay-dialer-reap".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

/// A worker thread with a bounded join.
struct WorkerThread {
    done: Receiver<()>,
    handle: Option<JoinHandle<()>>,
}

impl WorkerThread {
    fn spawn(name: String, work: impl FnOnce() + Send + 'static) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let handle = thread::Builder::new()
            .name(name)
            .spawn(move || {
                work();
                let _ = tx.send(());
            })
            .ok()?;
        Some(Self {
            done: rx,
            handle: Some(handle),
        })
    }

    fn join(mut self, timeout: Duration) {
        match self.done.recv_timeout(timeout) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(handle) = self.handle.take() {
                    let _ = handle.join();
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                // Detach: the thread is bounded by the killed process and closed pipes.
                self.handle.take();
            }
        }
    }

    #[cfg(all(test, unix))]
    fn finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

/// The command dialer's stdin/stdout behind bounded non-blocking channels.
struct ChildIo {
    child: Option<Arc<Mutex<Child>>>,
    group: Option<u32>,
    watch: Mutex<Option<SyncSender<()>>>,
    armed: Arc<AtomicBool>,
    watchdog: Option<WorkerThread>,
    stdin: Option<SyncSender<Vec<u8>>>,
    stdout: Option<Receiver<Vec<u8>>>,
    pending: Vec<u8>,
    read_timeout_ms: AtomicU64,
    reader: Option<WorkerThread>,
    writer: Option<WorkerThread>,
}

impl ChildIo {
    fn new(parts: ChildParts) -> Self {
        let ChildParts {
            child,
            group,
            watch,
            watchdog,
            armed,
            stdin,
            stdout,
        } = parts;
        let mut stdin = stdin;
        let mut stdout = stdout;
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(CHILD_QUEUE);
        let (out_tx, out_rx) = mpsc::sync_channel::<Vec<u8>>(CHILD_QUEUE);
        let reader = WorkerThread::spawn("relay-dialer-read".into(), move || {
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
        });
        let writer = WorkerThread::spawn("relay-dialer-write".into(), move || {
            while let Ok(chunk) = rx.recv() {
                if stdin.write_all(&chunk).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        });
        Self {
            child: Some(child),
            group,
            watch: Mutex::new(Some(watch)),
            armed,
            watchdog,
            stdin: Some(tx),
            stdout: Some(out_rx),
            pending: Vec::new(),
            read_timeout_ms: AtomicU64::new(u64::MAX),
            reader,
            writer,
        }
    }

    fn disarm_watchdog(&self) {
        self.armed.store(false, Ordering::Release);
        if let Ok(mut watch) = self.watch.lock() {
            watch.take();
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
                Err(RecvTimeoutError::Timeout) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "dialer read timeout",
                    ));
                }
                Err(RecvTimeoutError::Disconnected) => {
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
        self.disarm_watchdog();
    }
}

impl Drop for ChildIo {
    fn drop(&mut self) {
        // Cancel and join the watchdog before kill/reap so it cannot signal
        // a process group id after the child is reaped and the id reused.
        self.disarm_watchdog();
        self.stdin.take();
        self.stdout.take();
        if let Some(watchdog) = self.watchdog.take() {
            watchdog.join(JOIN_TIMEOUT);
        }
        let Some(child) = self.child.take() else {
            return;
        };
        kill_tree(&child, self.group);
        if let Some(writer) = self.writer.take() {
            writer.join(JOIN_TIMEOUT);
        }
        if let Some(reader) = self.reader.take() {
            reader.join(JOIN_TIMEOUT);
        }
        wait_or_reap(child, REAP_TIMEOUT);
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &std::path::Path, body: &str) -> String {
        let path = dir.join("dialer.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path.display().to_string()
    }

    #[test]
    fn connected_disarms_and_finishes_the_watchdog() {
        let dir = tempfile::tempdir().unwrap();
        let program = script(dir.path(), "printf 'ready\\n'; sleep 30");
        let mut io = spawn(&program, "relay.corp.test", 443, Duration::from_secs(30)).unwrap();
        let mut buf = [0u8; 16];
        io.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let read = io.read(&mut buf).unwrap();
        assert_eq!(buf.get(..read).unwrap(), b"ready\n");
        io.connected();
        let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while !io.watchdog.as_ref().is_some_and(WorkerThread::finished) {
            assert!(Instant::now() < deadline, "watchdog did not exit on disarm");
            thread::sleep(Duration::from_millis(10));
        }
        let started = Instant::now();
        drop(io);
        assert!(started.elapsed() < REAP_TIMEOUT, "drop must be bounded");
    }

    #[test]
    fn watchdog_timeout_kills_the_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let program = script(
            dir.path(),
            &format!("sleep 30 & echo $! > '{}'; sleep 30", pidfile.display()),
        );
        let io = spawn(&program, "relay.test", 443, Duration::from_secs(2)).unwrap();
        let deadline = Instant::now().checked_add(Duration::from_secs(3)).unwrap();
        while !pidfile.exists() {
            assert!(Instant::now() < deadline, "helper did not start");
            thread::sleep(Duration::from_millis(10));
        }
        let pid: u32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        while terminator_core::signals::process_alive(pid) {
            assert!(
                Instant::now() < deadline,
                "watchdog did not kill the helper"
            );
            thread::sleep(Duration::from_millis(20));
        }
        let started = Instant::now();
        drop(io);
        assert!(started.elapsed() < REAP_TIMEOUT, "drop must be bounded");
    }

    #[test]
    fn drop_reaps_the_root_without_a_zombie() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("root-pid");
        let program = script(
            dir.path(),
            &format!("echo $$ > '{}'; echo ready; sleep 30", pidfile.display()),
        );
        let mut io = spawn(&program, "relay.test", 443, Duration::from_secs(30)).unwrap();
        io.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut buf = [0u8; 16];
        let read = io.read(&mut buf).unwrap();
        assert_eq!(buf.get(..read).unwrap(), b"ready\n");
        let pid: u32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let started = Instant::now();
        drop(io);
        assert!(started.elapsed() < Duration::from_secs(2), "drop hung");
        let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while terminator_core::signals::process_alive(pid) {
            assert!(Instant::now() < deadline, "root helper was not reaped");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn drop_kills_the_whole_process_group_without_hanging() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("child-pid");
        let program = script(
            dir.path(),
            &format!(
                "sleep 30 & echo $! > '{}'; echo ready; sleep 30",
                pidfile.display()
            ),
        );
        let mut io = spawn(&program, "relay.test", 443, Duration::from_secs(30)).unwrap();
        io.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut buf = [0u8; 16];
        let read = io.read(&mut buf).unwrap();
        assert_eq!(buf.get(..read).unwrap(), b"ready\n");
        let pid: u32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let started = Instant::now();
        drop(io);
        assert!(started.elapsed() < Duration::from_secs(2), "drop hung");
        let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while terminator_core::signals::process_alive(pid) {
            assert!(Instant::now() < deadline, "group member survived drop");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
