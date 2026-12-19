//! `relay-audit.log`: one JSON line per terminal or chat event of a phone
//! (`remote-terminal-v1`). 0600, rotated at 1 MiB into one older file.
//! Only the relay worker writes it. Never typed or chat text: a chat send
//! records its byte count.
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use terminator_core::remote_relay::AuditEntry;

const FILE: &str = "relay-audit.log";
const OLD: &str = "relay-audit.log.1";
const MAX_BYTES: u64 = 1024 * 1024;
/// Lines kept for Settings → iPhone Activity.
pub(crate) const RECENT: usize = 50;

pub(crate) struct Audit {
    file: PathBuf,
    old: PathBuf,
    recent: VecDeque<AuditEntry>,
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
        }
    }

    /// Adds one line. A write failure loses the line, never the event.
    pub(crate) fn record(&mut self, entry: AuditEntry) {
        if let Ok(mut line) = serde_json::to_vec(&entry) {
            line.push(b'\n');
            let _ = self.append(&line);
        }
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
