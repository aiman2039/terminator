//! Hook events kept while the daemon is down (`$data/hook-spool/`).
//!
//! The hook helper appends an event it could not deliver; the daemon takes
//! them at start and on each new hook event, in order. The spool is bounded
//! (oldest dropped) and private (0700 folder, 0600 files). Observational
//! only: a spooled event never makes the hook print a decision.
use crate::HookEvent;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// Most events kept.
pub const MAX_EVENTS: usize = 256;
/// Most bytes kept.
pub const MAX_BYTES: usize = 1024 * 1024;
/// A spooled permission request older than this never opens a prompt the
/// phone may answer.
pub const FRESH_SECS: u64 = 60;
/// Events older than this are dropped unread.
pub const MAX_AGE_SECS: u64 = 60 * 60;

/// One spooled event and when the hook ran (Unix seconds).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spooled {
    pub at: u64,
    pub event: HookEvent,
    /// The terminal's token the hook would have sent; the daemon checks it
    /// like the token of a live hook connection.
    #[serde(default)]
    pub token: String,
}

impl Spooled {
    /// Young enough to open a phone prompt at `now`.
    #[must_use]
    pub fn fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.at) <= FRESH_SECS
    }
}

/// The spool folder in data folder `data`.
#[must_use]
pub fn dir(data: &Path) -> PathBuf {
    data.join("hook-spool")
}

fn events_file(data: &Path) -> PathBuf {
    dir(data).join("events.jsonl")
}

/// Something may wait in the spool (a cheap check before [`drain`]).
#[must_use]
pub fn pending(data: &Path) -> bool {
    fs::metadata(events_file(data)).is_ok_and(|m| m.len() > 0)
}

fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

#[cfg(unix)]
fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

#[cfg(not(unix))]
fn private_options() -> OpenOptions {
    OpenOptions::new()
}

/// Holds the spool lock; other hook helpers and the daemon wait.
fn lock(data: &Path) -> io::Result<File> {
    private_dir(&dir(data))?;
    let file = private_options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir(data).join("lock"))?;
    file.lock_exclusive()?;
    Ok(file)
}

fn read(data: &Path) -> io::Result<Vec<Spooled>> {
    let file = match File::open(events_file(data)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        file => file?,
    };
    Ok(BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str(&line).ok())
        .collect())
}

/// Writes `entries`, dropping the oldest past the bounds.
fn write(data: &Path, entries: &[Spooled]) -> io::Result<()> {
    let mut lines: Vec<String> = entries
        .iter()
        .filter_map(|e| serde_json::to_string(e).ok())
        .collect();
    let excess = lines.len().saturating_sub(MAX_EVENTS);
    lines.drain(..excess);
    while lines
        .iter()
        .map(|l| l.len().saturating_add(1))
        .sum::<usize>()
        > MAX_BYTES
    {
        lines.remove(0);
    }
    let path = events_file(data);
    if lines.is_empty() {
        return match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    }
    let temporary = path.with_extension("tmp");
    let mut file = private_options()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary)?;
    for line in &lines {
        writeln!(file, "{line}")?;
    }
    file.sync_all()?;
    fs::rename(temporary, path)
}

/// Appends one event the daemon did not take. The full details of a
/// permission prompt (file content, commands) are never written to disk.
///
/// # Errors
/// Fails when the spool cannot be locked, read or written.
pub fn append(data: &Path, mut event: HookEvent, token: String, at: u64) -> io::Result<()> {
    if let Some(prompt) = &mut event.prompt {
        prompt.drop_details();
    }
    let _lock = lock(data)?;
    let mut entries = read(data)?;
    entries.push(Spooled { at, event, token });
    write(data, &entries)
}

/// Gives each spooled event to `take`, oldest first; an event for which it
/// returns `false` stays. Events older than [`MAX_AGE_SECS`] are dropped.
///
/// # Errors
/// Fails when the spool cannot be locked, read or written.
pub fn drain(data: &Path, now: u64, mut take: impl FnMut(&Spooled) -> bool) -> io::Result<()> {
    if !pending(data) {
        return Ok(());
    }
    let _lock = lock(data)?;
    let kept: Vec<Spooled> = read(data)?
        .into_iter()
        .filter(|e| now.saturating_sub(e.at) <= MAX_AGE_SECS)
        .filter(|e| !take(e))
        .collect();
    write(data, &kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(n: u64) -> HookEvent {
        crate::tests::event(n, crate::AgentState::Running)
    }

    #[test]
    fn spooled_events_drain_in_order_and_stay_bounded_and_private() {
        let dir_ = tempfile::tempdir().unwrap();
        let data = dir_.path();
        assert!(!pending(data));
        for n in 0..300 {
            append(data, event(n), "t".into(), 1_000).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(dir(data)), 0o700);
            assert_eq!(mode(events_file(data)), 0o600);
        }
        let mut seen = Vec::new();
        drain(data, 1_010, |e| {
            seen.push(e.event.sequence.unwrap());
            e.event.sequence != Some(299)
        })
        .unwrap();
        assert_eq!(seen.len(), MAX_EVENTS, "the oldest were dropped");
        assert_eq!(seen.first(), Some(&44));
        assert_eq!(seen.last(), Some(&299));
        // A refused event stays for the next drain.
        let mut again = Vec::new();
        drain(data, 1_010, |e| {
            again.push(e.event.sequence.unwrap());
            true
        })
        .unwrap();
        assert_eq!(again, [299]);
        assert!(!pending(data));
    }

    #[test]
    fn permission_details_never_reach_the_spool_file() {
        use crate::remote_relay::{PromptSignal, prompt};
        let dir_ = tempfile::tempdir().unwrap();
        let input = serde_json::json!({"file_path": "/a", "content": "secret-text"});
        let mut hook = event(1);
        hook.prompt = Some(PromptSignal::Open {
            key: "k".into(),
            tool: "Write".into(),
            summary: "/a".into(),
            truncated: Some(true),
            complete: false,
            details: prompt::tool_details("Write", &input, None),
        });
        append(dir_.path(), hook, "t".into(), 1_000).unwrap();
        let text = fs::read_to_string(events_file(dir_.path())).unwrap();
        assert!(text.contains("\"Write\"") && !text.contains("secret-text"));
    }

    #[test]
    fn old_events_are_dropped_and_freshness_is_sixty_seconds() {
        let dir_ = tempfile::tempdir().unwrap();
        append(dir_.path(), event(1), String::new(), 0).unwrap();
        let mut seen = 0;
        drain(dir_.path(), MAX_AGE_SECS + 1, |_| {
            seen += 1;
            true
        })
        .unwrap();
        assert_eq!(seen, 0);
        let spooled = Spooled {
            at: 100,
            event: event(1),
            token: String::new(),
        };
        assert!(spooled.fresh(160));
        assert!(!spooled.fresh(161));
    }
}
