//! One phone stream: a terminal (tap, offsets, replay of unacknowledged
//! frames) or a chat. Output frames carry the stream offset of their first
//! byte, so a phone that reconnects can resume where it stopped.
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use terminator_relay_proto::chat::ChatTurn;
use terminator_relay_proto::term::binary::{Output, flags};
use terminator_relay_proto::term::{MAX_OUTPUT_CHUNK, Mode};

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
    /// Time (ms) of the newest resync snapshot of this stream.
    pub last_resync_ms: Option<u64>,
}

impl Term {
    pub(super) fn new(mode: Mode, tap: Arc<Tap>) -> Self {
        Self {
            mode,
            tap: Some(tap),
            sent: 0,
            acked: 0,
            replay: VecDeque::new(),
            pending: Vec::new(),
            pending_since: None,
            size: None,
            phone_sized: false,
            last_key: None,
            seq: None,
            inputs: VecDeque::new(),
            last_resync_ms: None,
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
            self.replay.push_back(frame);
        }
        out
    }

    /// The phone has every byte before `off`.
    pub(super) fn ack(&mut self, off: u64) {
        let off = off.min(self.sent);
        self.acked = self.acked.max(off);
        while self.replay.front().is_some_and(|f| f.end() <= self.acked) {
            self.replay.pop_front();
        }
    }

    /// Frames from `last_off` on, for a resume; `None` when they are gone.
    pub(super) fn replay_from(&mut self, stream: u32, last_off: u64) -> Option<Vec<Vec<u8>>> {
        if last_off > self.sent || last_off < self.acked {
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
