//! Runs the agent program of a chat and moves lines between it and the
//! chat's [`Runtime`](super::Runtime).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use terminator_core::chat::PROGRAM;
use terminator_core::signals::{ProcSignal, signal_group};

use super::Handle;
use crate::server::relock;

/// Longest protocol line. A longer one ends the chat.
const MAX_LINE: u64 = 64 * 1024 * 1024;
/// Most stderr kept for error messages.
const STDERR_LIMIT: usize = 4 * 1024;
/// After its stdin closes, the agent gets this long to end.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// After the agent ends, the rest of its stderr gets this long to arrive. A
/// program it left behind can hold the pipe open.
const STDERR_GRACE: Duration = Duration::from_secs(1);
const NOT_INSTALLED: &str = "Connor is not installed. Chat needs the `connor` program on PATH.";

/// `program` runs instead of the `connor` on PATH in tests.
pub(super) fn start(handle: Arc<Handle>, program: Option<PathBuf>) {
    thread::spawn(move || {
        let program = program.or_else(|| terminator_core::find_command(PROGRAM));
        let reason = match program {
            Some(program) => run(&handle, &program),
            None => NOT_INSTALLED.to_owned(),
        };
        handle.update(|r| r.ended(reason));
    });
}

fn command(program: &Path, folder: &Path, trust: bool) -> Command {
    let mut command = terminator_core::command(program);
    command
        .arg("acp")
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // A chat works in the open folder, so its changes show in the Git panel,
    // and it asks before it runs a command. The user's own values win.
    for (name, value) in [("CONNOR_WORKTREES", "off"), ("CONNOR_PERMISSIONS", "ask")] {
        if std::env::var_os(name).is_none() {
            command.env(name, value);
        }
    }
    if trust {
        command.env("CONNOR_TRUST_REPO", "1");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// Runs the agent to its end; returns why it ended.
fn run(handle: &Arc<Handle>, program: &Path) -> String {
    let (folder, trust) = handle.read(|r| (r.folder.clone(), r.trust));
    let mut child = match command(program, &folder, trust).spawn() {
        Ok(child) => child,
        Err(err) => return format!("Cannot start {}: {err}", program.display()),
    };
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        stop(&mut child);
        return "The agent program has no input or output".into();
    };
    let (outbox, lines) = mpsc::channel();
    thread::spawn(move || write_lines(stdin, &lines));
    let log = Arc::new(Mutex::new(Vec::new()));
    let tail = Arc::clone(&log);
    let (log_done, log_end) = mpsc::channel::<()>();
    thread::spawn(move || {
        keep_tail(stderr, &tail);
        drop(log_done);
    });
    handle.update(|r| r.connect(outbox));
    let reader = Arc::clone(handle);
    thread::spawn(move || {
        read_lines(stdout, &reader);
        reader.finish_reading();
    });
    handle.wait_end();
    stop(&mut child);
    // Returns when the reader drops its end.
    let _ = log_end.recv_timeout(STDERR_GRACE);
    let log = String::from_utf8_lossy(&relock(&log)).trim().to_owned();
    if log.is_empty() {
        "The agent program stopped".into()
    } else {
        format!("The agent program stopped: {log}")
    }
}

fn write_lines(mut stdin: ChildStdin, lines: &mpsc::Receiver<String>) {
    for line in lines {
        let sent = stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush());
        if sent.is_err() {
            return;
        }
    }
}

fn read_lines(stdout: impl Read, handle: &Handle) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if !line.ends_with(b"\n") => return,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line);
                handle.update(|r| r.receive(&text));
            }
        }
    }
}

fn keep_tail(mut stderr: impl Read, tail: &Mutex<Vec<u8>>) {
    let mut buffer = [0u8; 1024];
    while let Ok(count) = stderr.read(&mut buffer) {
        if count == 0 {
            return;
        }
        let mut tail = relock(tail);
        tail.extend_from_slice(buffer.get(..count).unwrap_or_default());
        let extra = tail.len().saturating_sub(STDERR_LIMIT);
        tail.drain(..extra);
    }
}

/// Waits for the end of the agent, then ends it and the programs it
/// started.
fn stop(child: &mut Child) {
    let start = Instant::now();
    while start.elapsed() < STOP_GRACE {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    // Not reaped yet, so the ID is still ours.
    let _ = signal_group(child.id(), ProcSignal::Kill);
    let _ = child.kill();
    let _ = child.wait();
}
