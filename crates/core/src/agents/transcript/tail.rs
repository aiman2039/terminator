//! Incremental read of a growing JSONL file from a byte offset. The first
//! read starts [`INITIAL_BYTES`] before the end; later reads take only new
//! bytes. A partial last line waits for its end. A file that got shorter
//! starts over.
use super::{Agent, INITIAL_BYTES, LINE_BYTES, READ_PER_POLL, Transcript};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::SystemTime;

/// Read size of one chunk.
const CHUNK: usize = 256 * 1024;

/// Opens the transcript file without following a link and checks the
/// opened descriptor is a regular file. A symlink, folder or FIFO is an
/// error and is never read or blocked on.
#[cfg(unix)]
fn open_transcript(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Transcript is not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[cfg(windows)]
fn open_transcript(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Transcript is not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open_transcript(path: &Path) -> std::io::Result<File> {
    let file = File::open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Transcript is not a regular file",
        ));
    }
    Ok(file)
}

/// True when the byte before `offset` is a line end.
fn after_line_end(file: &mut File, offset: u64) -> std::io::Result<bool> {
    file.seek(SeekFrom::Start(offset.saturating_sub(1)))?;
    let mut byte = [0u8; 1];
    file.read_exact(&mut byte)?;
    Ok(&byte == b"\n")
}

/// Length and change time of a SQLite store and its write-ahead log,
/// refusing anything that is not a plain file. The log carries the newest
/// writes, so it is part of the stamp.
fn store_stamp(path: &Path) -> std::io::Result<(u64, Option<SystemTime>)> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Transcript is not a regular file",
        ));
    }
    let mut len = meta.len();
    let mut modified = meta.modified().ok();
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    if let Ok(meta) = std::fs::symlink_metadata(Path::new(&log))
        && meta.is_file()
    {
        len = len.saturating_add(meta.len());
        modified = modified.max(meta.modified().ok());
    }
    Ok((len, modified))
}

#[derive(Clone, Debug)]
pub struct Tail {
    pub agent: Agent,
    /// Next byte to read.
    offset: u64,
    /// Length and change time seen by the last complete read.
    stamp: Option<(u64, Option<SystemTime>)>,
    /// Bytes of a line without its end yet.
    partial: Vec<u8>,
    /// Drop bytes up to the next line end (a giant line, or the cut first
    /// line of the initial read).
    pub(super) skipping: bool,
    started: bool,
    /// Cursor store: the root blob id of the last read.
    root: Option<String>,
    pub transcript: Transcript,
}

impl Tail {
    #[must_use]
    pub fn new(agent: Agent) -> Self {
        Self {
            agent,
            offset: 0,
            stamp: None,
            partial: Vec::new(),
            skipping: false,
            started: false,
            root: None,
            transcript: Transcript::default(),
        }
    }

    /// Reads what `path` gained since the last poll. True when the turns
    /// may have changed. Blocking: call it off the GUI thread. `stop` ends
    /// the read early; the next poll goes on from there.
    pub fn poll(&mut self, path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
        if self.agent == Agent::Cursor {
            return self.poll_store(path, stop);
        }
        self.poll_lines(path, stop)
    }

    fn poll_lines(&mut self, path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
        let mut file = open_transcript(path)?;
        let meta = file.metadata()?;
        let (len, modified) = (meta.len(), meta.modified().ok());
        if self.stamp == Some((len, modified)) {
            return Ok(false);
        }
        let mut changed = false;
        if len < self.offset {
            // Truncated or replaced: start over.
            *self = Self::new(self.agent);
            changed = true;
        }
        if !self.started {
            self.started = true;
            self.offset = len.saturating_sub(INITIAL_BYTES);
            // A start inside a line drops that line's rest.
            self.skipping = self.offset > 0 && !after_line_end(&mut file, self.offset)?;
        }
        let end = len.min(self.offset.saturating_add(READ_PER_POLL));
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = file.take(end.saturating_sub(self.offset));
        let mut chunk = vec![0; CHUNK];
        loop {
            if stop() {
                return Ok(changed);
            }
            let read = reader.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            self.offset = self.offset.saturating_add(read as u64);
            self.feed(chunk.get(..read).unwrap_or_default());
            changed = true;
        }
        if self.offset >= len {
            self.stamp = Some((len, modified));
        }
        Ok(changed)
    }

    /// Cursor keeps one SQLite store per conversation: when the store (or
    /// its write-ahead log) changes, the whole conversation is read again and
    /// the turns are replaced. The store must be a plain file.
    fn poll_store(&mut self, path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
        let stamp = store_stamp(path)?;
        if self.stamp == Some(stamp) {
            return Ok(false);
        }
        let (root, transcript) = super::cursor::read(path, stop)?;
        self.stamp = Some(stamp);
        if self.root.as_deref() == Some(root.as_str()) {
            return Ok(false);
        }
        self.root = Some(root);
        self.transcript = transcript;
        Ok(true)
    }

    /// Splits `bytes` into lines and parses each complete one.
    pub(super) fn feed(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        while !rest.is_empty() {
            let (piece, ended, next) = match rest.iter().position(|b| *b == b'\n') {
                Some(at) => (
                    rest.get(..at).unwrap_or_default(),
                    true,
                    rest.get(at.saturating_add(1)..).unwrap_or_default(),
                ),
                None => (rest, false, &[][..]),
            };
            rest = next;
            if self.skipping {
                self.skipping = !ended;
                continue;
            }
            self.partial.extend_from_slice(piece);
            if self.partial.len() > LINE_BYTES {
                self.partial = Vec::new();
                self.transcript.skipped = self.transcript.skipped.saturating_add(1);
                self.skipping = !ended;
                continue;
            }
            if ended {
                let line = std::mem::take(&mut self.partial);
                self.transcript
                    .push_line(self.agent, &String::from_utf8_lossy(&line));
            }
        }
    }
}
