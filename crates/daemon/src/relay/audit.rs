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
    pub(crate) fn new(data: &Path) -> Self {
        Self {
            file: data.join(FILE),
            old: data.join(OLD),
            recent: VecDeque::new(),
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

    fn append(&self, line: &[u8]) -> std::io::Result<()> {
        let size = std::fs::metadata(&self.file).map_or(0, |m| m.len());
        if size.saturating_add(line.len() as u64) > MAX_BYTES {
            std::fs::rename(&self.file, &self.old)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&self.file)?;
        file.write_all(line)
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
}
