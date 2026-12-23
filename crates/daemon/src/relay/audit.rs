//! `relay-audit.log`: one JSON line per terminal or chat event of a phone
//! (`remote-terminal-v1`). 0600, rotated at 1 MiB into one older file.
//! Only the relay worker writes it. Never typed or chat text: a chat send
//! records its byte count.
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use terminator_core::remote_relay::AuditEntry;

const FILE: &str = "relay-audit.log";
const OLD: &str = "relay-audit.log.1";
const MAX_BYTES: u64 = 1024 * 1024;
/// Equal refusals of one device in this time are one line and a count, so a
/// paired phone cannot push older events out of the log.
const MERGE_SECS: u64 = 600;
/// Lines kept for Settings → iPhone Activity.
pub(crate) const RECENT: usize = 50;

pub(crate) struct Audit {
    file: PathBuf,
    old: PathBuf,
    recent: VecDeque<AuditEntry>,
    /// Refusals that have a line already, by (device, event, code). The
    /// session or notice id is not part of the key: the phone chooses it.
    refusals: HashMap<(String, String, String), Repeats>,
}

/// Repeats of one refusal since its last line.
struct Repeats {
    since: u64,
    count: u64,
}

fn repeated(code: &str, count: u64) -> String {
    format!("{code} (repeated {count} times)")
}

impl Audit {
    /// Settings → Activity starts with the newest lines of the log, so a
    /// daemon restart does not hide earlier events.
    pub(crate) fn new(data: &Path) -> Self {
        let file = data.join(FILE);
        let mut recent = VecDeque::new();
        // The log rotates at MAX_BYTES, so this read is bounded.
        let text = terminator_core::secret_file::read_secret_limited(&file, MAX_BYTES)
            .ok()
            .flatten()
            .unwrap_or_default();
        for line in text.split(|byte| *byte == b'\n') {
            if let Ok(entry) = serde_json::from_slice::<AuditEntry>(line) {
                recent.push_back(entry);
                if recent.len() > RECENT {
                    recent.pop_front();
                }
            }
        }
        Self {
            file,
            old: data.join(OLD),
            recent,
            refusals: HashMap::new(),
        }
    }

    /// Adds a refusal; its `detail` is the error code. The first one is a
    /// line at once. Repeats only count, and [`Self::flush`] writes the count.
    pub(crate) fn refuse(&mut self, mut entry: AuditEntry) {
        self.flush(entry.at);
        let key = (
            entry.device.clone(),
            entry.event.clone(),
            entry.detail.clone(),
        );
        let Some(repeats) = self.refusals.get_mut(&key) else {
            let since = entry.at;
            self.refusals.insert(key, Repeats { since, count: 0 });
            self.record(entry);
            return;
        };
        let old = repeated(&entry.detail, repeats.count);
        repeats.count = repeats.count.saturating_add(1);
        let new = repeated(&entry.detail, repeats.count);
        // Activity shows the count at once.
        let shown = self.recent.iter_mut().rev().find(|line| {
            line.device == entry.device
                && line.event == entry.event
                && (line.detail == entry.detail || line.detail == old)
        });
        if let Some(line) = shown {
            line.detail = new;
        } else {
            entry.detail = new;
            self.show(entry);
        }
    }

    /// Writes the counts whose time is over. A refusal that did not repeat
    /// is forgotten, so its next use is a line again.
    pub(crate) fn flush(&mut self, now: u64) {
        let mut lines = Vec::new();
        self.refusals.retain(|(device, event, code), repeats| {
            if now.saturating_sub(repeats.since) < MERGE_SECS {
                return true;
            }
            if repeats.count == 0 {
                return false;
            }
            lines.push(AuditEntry {
                at: now,
                device: device.clone(),
                event: event.clone(),
                session: String::new(),
                detail: repeated(code, repeats.count),
            });
            repeats.since = now;
            repeats.count = 0;
            true
        });
        for line in lines {
            // The written line replaces its live copy in Activity.
            self.recent.retain(|old| {
                old.device != line.device || old.event != line.event || old.detail != line.detail
            });
            self.record(line);
        }
    }

    /// Adds one line. A write failure loses the line, never the event.
    pub(crate) fn record(&mut self, entry: AuditEntry) {
        if let Ok(mut line) = serde_json::to_vec(&entry) {
            line.push(b'\n');
            let _ = self.append(&line);
        }
        self.show(entry);
    }

    fn show(&mut self, entry: AuditEntry) {
        self.recent.push_back(entry);
        while self.recent.len() > RECENT {
            self.recent.pop_front();
        }
    }

    fn append(&self, line: &[u8]) -> Result<(), terminator_core::secret_file::SecretFileError> {
        let mut file = terminator_core::secret_file::open_append_secret(&self.file)?;
        let size = file.metadata()?.len();
        if size.saturating_add(line.len() as u64) > MAX_BYTES {
            drop(file);
            std::fs::rename(&self.file, &self.old)?;
            file = terminator_core::secret_file::open_append_secret(&self.file)?;
        }
        file.write_all(line)?;
        Ok(())
    }

    pub(crate) fn recent(&self) -> Vec<AuditEntry> {
        self.recent.iter().cloned().collect()
    }
}

/// An entry stamped now.
pub(crate) fn entry(device: &str, event: &str, session: &str, detail: &str) -> AuditEntry {
    AuditEntry {
        at: super::now_ms() / 1000,
        device: device.to_owned(),
        event: event.to_owned(),
        session: session.to_owned(),
        detail: detail.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_file_is_private_rotates_and_keeps_recent_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut audit = Audit::new(dir.path());
        audit.record(entry("d", "term_open", "s1", "view"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let big = "x".repeat(4096);
        for _ in 0..300 {
            audit.record(entry("d", "refused", "s1", &big));
        }
        assert!(dir.path().join(OLD).exists());
        assert!(std::fs::metadata(dir.path().join(FILE)).unwrap().len() <= MAX_BYTES);
        assert_eq!(audit.recent().len(), RECENT);
    }

    #[cfg(unix)]
    #[test]
    fn audit_refuses_a_symlink_and_tightens_a_permissive_log() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, b"keep").unwrap();
        symlink(&target, dir.path().join(FILE)).unwrap();
        let mut audit = Audit::new(dir.path());
        audit.record(entry("d", "term_open", "s1", "view"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert_eq!(audit.recent().len(), 1);

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        std::fs::write(&file, b"{}\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut audit = Audit::new(dir.path());
        audit.record(entry("d", "term_open", "s2", "view"));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"s2\""));
    }

    #[test]
    fn repeated_refusals_are_one_line_with_a_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut audit = Audit::new(dir.path());
        let log = || std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        let refusal = |device: &str, notice: u64, at| AuditEntry {
            at,
            ..entry(device, "refused", &notice.to_string(), "forbidden")
        };
        audit.record(entry("d", "scope", "", "notices"));
        for n in 0..10_000 {
            audit.refuse(refusal("d", n, 1_000 + n / 100));
        }
        audit.refuse(refusal("other", 1, 1_100));
        assert_eq!(log().lines().count(), 3);
        let recent = audit.recent();
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].event, "scope", "older events stay");
        assert_eq!(recent[1].detail, "forbidden (repeated 9999 times)");
        audit.flush(1_000 + MERGE_SECS);
        assert_eq!(log().lines().count(), 4);
        assert!(log().contains("forbidden (repeated 9999 times)"));
        assert_eq!(audit.recent().len(), 3);
        // Quiet for a full period: the next refusal is a line again.
        audit.flush(1_000 + 2 * MERGE_SECS);
        audit.refuse(refusal("d", 1, 1_001 + 2 * MERGE_SECS));
        assert_eq!(log().lines().count(), 5);
    }

    #[test]
    fn activity_survives_a_daemon_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut audit = Audit::new(dir.path());
        for n in 0..(RECENT + 5) {
            audit.record(entry("d", "term_open", &format!("s{n}"), "view"));
        }
        // A damaged line is skipped, not fatal.
        let mut damaged = std::fs::OpenOptions::new()
            .append(true)
            .open(dir.path().join(FILE))
            .unwrap();
        damaged.write_all(b"{not json\n").unwrap();
        let reopened = Audit::new(dir.path());
        let recent = reopened.recent();
        assert_eq!(recent.len(), RECENT);
        assert_eq!(recent.last().unwrap().session, format!("s{}", RECENT + 4));
        assert_eq!(recent.first().unwrap().session, "s5");
    }
}
