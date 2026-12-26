//! One phone stream: a terminal (tap, offsets, replay of unacknowledged
//! frames) or a chat. Output frames carry the stream offset of their first
//! byte, so a phone that reconnects can resume where it stopped.
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use terminator_relay_proto::chat::ChatTurn;
use terminator_relay_proto::term::binary::{Output, flags};
use terminator_relay_proto::term::{ACK_WINDOW, MAX_OUTPUT_CHUNK, Mode, error_code as term_code};

use super::tap::Tap;

/// One sent output frame, kept until the phone acknowledges it.
pub(super) struct Frame {
    pub off: u64,
    pub flags: u8,
    pub bytes: Vec<u8>,
}

impl Frame {
    fn end(&self) -> u64 {
        self.off.saturating_add(self.bytes.len() as u64)
    }
}

pub(super) struct Term {
    pub mode: Mode,
    /// `None` while paused.
    pub tap: Option<Arc<Tap>>,
    /// Next offset to send.
    pub sent: u64,
    pub acked: u64,
    pub replay: VecDeque<Frame>,
    /// Bytes in `replay`, capped at `ACK_WINDOW`.
    replay_bytes: usize,
    /// Oldest offset removed from `replay` or replaced by a resync.
    replay_start: u64,
    /// Taken from the tap, not sent yet.
    pub pending: Vec<u8>,
    pub pending_since: Option<Instant>,
    /// Last size sent: rows, cols, owner.
    pub size: Option<(u16, u16, &'static str)>,
    /// The phone set the size (no desktop was attached).
    pub phone_sized: bool,
    pub last_key: Option<Instant>,
    /// Newest typed-key `seq`.
    pub seq: Option<u32>,
    /// Typed-key frame times (ms) in the last second.
    pub inputs: VecDeque<u64>,
    /// Time (ms) of the newest resync snapshot of this stream; 0 is never.
    pub last_resync_ms: u64,
    /// Bumped on pause, unpause and demotion; queued input of an older
    /// epoch is cancelled.
    pub epoch: u64,
    /// Pause/unpause times (ms) in the last second.
    toggles: VecDeque<u64>,
}

impl Term {
    pub(super) fn new(mode: Mode, tap: Arc<Tap>) -> Self {
        Self {
            mode,
            tap: Some(tap),
            sent: 0,
            acked: 0,
            replay: VecDeque::new(),
            replay_bytes: 0,
            replay_start: 0,
            pending: Vec::new(),
            pending_since: None,
            size: None,
            phone_sized: false,
            last_key: None,
            seq: None,
            inputs: VecDeque::new(),
            last_resync_ms: 0,
            epoch: 0,
            toggles: VecDeque::new(),
        }
    }

    /// Counts one pause or unpause; `LIMIT` above the per-second limit.
    pub(super) fn toggle(&mut self, now_ms: u64) -> Result<(), &'static str> {
        const TOGGLES_PER_SECOND: usize = 10;
        while self
            .toggles
            .front()
            .is_some_and(|at| now_ms.saturating_sub(*at) >= 1000)
        {
            self.toggles.pop_front();
        }
        if self.toggles.len() >= TOGGLES_PER_SECOND {
            return Err(term_code::LIMIT);
        }
        self.toggles.push_back(now_ms);
        Ok(())
    }

    /// Clears the replay for a resync snapshot that starts at `sent`.
    pub(super) fn reset_replay(&mut self) {
        self.replay.clear();
        self.replay_bytes = 0;
        self.replay_start = self.sent;
    }

    /// Drops the oldest replay frames above `ACK_WINDOW`: a resume from a
    /// dropped offset gets a new resync snapshot.
    fn trim_replay(&mut self) {
        let cap = usize::try_from(ACK_WINDOW).unwrap_or(usize::MAX);
        while self.replay_bytes > cap {
            let Some(front) = self.replay.pop_front() else {
                self.replay_bytes = 0;
                break;
            };
            self.replay_bytes = self.replay_bytes.saturating_sub(front.bytes.len());
            self.replay_start = self.replay_start.max(front.end());
        }
    }

    /// Output frames for `bytes` (split at [`MAX_OUTPUT_CHUNK`]); the first
    /// frame gets `first_flags`, the last `last_flags`.
    pub(super) fn frames(
        &mut self,
        stream: u32,
        bytes: &[u8],
        (first_flags, last_flags): (u8, u8),
    ) -> Vec<Vec<u8>> {
        let chunks: Vec<&[u8]> = if bytes.is_empty() {
            vec![&[][..]]
        } else {
            bytes.chunks(MAX_OUTPUT_CHUNK).collect()
        };
        let last = chunks.len().saturating_sub(1);
        let mut out = Vec::with_capacity(chunks.len());
        for (i, chunk) in chunks.into_iter().enumerate() {
            let mut flag = 0;
            if i == 0 {
                flag |= first_flags;
            }
            if i == last {
                flag |= last_flags;
            }
            let frame = Frame {
                off: self.sent,
                flags: flag,
                bytes: chunk.to_vec(),
            };
            self.sent = frame.end();
            if let Ok(encoded) = encode(stream, &frame) {
                out.push(encoded);
            }
            self.replay_bytes = self.replay_bytes.saturating_add(frame.bytes.len());
            self.replay.push_back(frame);
            self.trim_replay();
        }
        out
    }

    /// The phone has every byte before `off`.
    pub(super) fn ack(&mut self, off: u64) {
        let off = off.min(self.sent);
        self.acked = self.acked.max(off);
        while let Some(front) = self.replay.front() {
            if front.end() > self.acked {
                break;
            }
            let front = self.replay.pop_front();
            if let Some(front) = front {
                self.replay_bytes = self.replay_bytes.saturating_sub(front.bytes.len());
                self.replay_start = self.replay_start.max(front.end());
            }
        }
    }

    /// Frames from `last_off` on, for a resume; `None` when they are gone.
    pub(super) fn replay_from(&mut self, stream: u32, last_off: u64) -> Option<Vec<Vec<u8>>> {
        if last_off > self.sent || last_off < self.acked || last_off < self.replay_start {
            return None;
        }
        self.ack(last_off);
        let mut out = Vec::new();
        for frame in &self.replay {
            let skip = usize::try_from(last_off.saturating_sub(frame.off)).ok()?;
            let rest = frame.bytes.get(skip..)?;
            let mut flag = frame.flags;
            if skip > 0 {
                flag &= !flags::SNAPSHOT_START;
            }
            let part = Frame {
                off: frame.off.saturating_add(skip as u64),
                flags: flag,
                bytes: rest.to_vec(),
            };
            out.push(encode(stream, &part).ok()?);
        }
        Some(out)
    }
}

fn encode(stream: u32, frame: &Frame) -> terminator_relay_proto::Result<Vec<u8>> {
    Output {
        stream,
        off: frame.off,
        flags: frame.flags,
        bytes: frame.bytes.clone(),
    }
    .encode()
}

pub(super) struct Chat {
    /// Turns sent, by index.
    pub sent: BTreeMap<u64, ChatTurn>,
    pub agent_state: Option<String>,
}

pub(super) enum Body {
    Term(Term),
    Chat(Chat),
}

pub(super) struct Stream {
    pub device: String,
    pub name: String,
    pub session: String,
    /// `None` while parked after a disconnect.
    pub peer: Option<[u8; 16]>,
    pub parked_ms: Option<u64>,
    /// The phone proved it knows this stream (open response was received).
    pub confirmed: bool,
    pub resume: String,
    /// Unix seconds.
    pub since: u64,
    pub body: Body,
}

impl Stream {
    pub(super) fn mode_name(&self) -> &'static str {
        match &self.body {
            Body::Term(term) => term.mode.as_str(),
            Body::Chat(_) => "chat",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_stays_inside_the_ack_window_and_resync_resets_it() {
        let mut term = Term::new(Mode::View, Arc::new(Tap::default()));
        let chunk = vec![b'x'; MAX_OUTPUT_CHUNK];
        for _ in 0..12 {
            term.frames(1, &chunk, (0, 0));
        }
        let bytes: usize = term.replay.iter().map(|frame| frame.bytes.len()).sum();
        assert!(
            bytes <= usize::try_from(ACK_WINDOW).unwrap(),
            "{bytes} replay bytes"
        );
        assert_eq!(term.acked, 0, "drop must not fake a phone ack");
        assert!(
            term.replay_start > 0,
            "dropped frames move the replay floor"
        );
        assert!(
            term.replay_from(1, 0).is_none(),
            "a dropped offset needs a resync"
        );
        let before = term.sent;
        term.reset_replay();
        assert_eq!(term.replay.len(), 0);
        assert_eq!((term.acked, term.sent), (0, before));
        assert_eq!(term.replay_start, before);
        let snapshot = vec![b's'; MAX_OUTPUT_CHUNK * 2];
        term.frames(1, &snapshot, (0, 0));
        let bytes: usize = term.replay.iter().map(|frame| frame.bytes.len()).sum();
        assert!(
            bytes <= usize::try_from(ACK_WINDOW).unwrap(),
            "{bytes} replay bytes"
        );
        assert!(term.replay_from(1, before).is_some());
    }

    #[test]
    fn pause_and_unpause_toggles_are_rate_limited() {
        let mut term = Term::new(Mode::Control, Arc::new(Tap::default()));
        for _ in 0..10 {
            assert!(term.toggle(1000).is_ok());
        }
        assert_eq!(term.toggle(1000), Err(term_code::LIMIT));
        assert!(term.toggle(2000).is_ok(), "the next second is open");
    }
}
