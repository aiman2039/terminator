//! Binary transport messages. A plaintext that starts with `{` is JSON;
//! `0x01` is terminal output (daemon → phone) and `0x02` is typed keys
//! (phone → daemon). Numbers are big-endian.
//!
//! - output: `0x01 || stream u32 || off u64 || flags u8 || bytes` (at most
//!   [`MAX_OUTPUT_CHUNK`] bytes). `off` is the stream offset of the first byte.
//! - input: `0x02 || stream u32 || seq u32 || bytes` (1 to [`MAX_INPUT`]
//!   bytes). `seq` grows by one per frame in a stream.

use super::{MAX_INPUT, MAX_OUTPUT_CHUNK};
use crate::{Error, Result};

pub const OUTPUT: u8 = 0x01;
pub const INPUT: u8 = 0x02;
const OUTPUT_HEADER: usize = 1 + 4 + 8 + 1;
const INPUT_HEADER: usize = 1 + 4 + 4;

/// Output frame flags.
pub mod flags {
    /// The first frame of a snapshot: the phone resets its terminal.
    pub const SNAPSHOT_START: u8 = 1;
    /// The last frame of a snapshot.
    pub const SNAPSHOT_END: u8 = 2;
    /// Output was dropped; this snapshot replaces the screen.
    pub const RESYNC: u8 = 4;
}

/// What a decrypted plaintext is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Json,
    Output,
    Input,
    Unknown,
}

#[must_use]
pub fn kind(plaintext: &[u8]) -> Kind {
    match plaintext.first() {
        Some(b'{') => Kind::Json,
        Some(&OUTPUT) => Kind::Output,
        Some(&INPUT) => Kind::Input,
        _ => Kind::Unknown,
    }
}

/// One output frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stream: u32,
    pub off: u64,
    pub flags: u8,
    pub bytes: Vec<u8>,
}

impl Output {
    pub fn encode(&self) -> Result<Vec<u8>> {
        if self.bytes.len() > MAX_OUTPUT_CHUNK {
            return Err(Error::TooLarge);
        }
        let mut out = Vec::with_capacity(OUTPUT_HEADER.saturating_add(self.bytes.len()));
        out.push(OUTPUT);
        out.extend_from_slice(&self.stream.to_be_bytes());
        out.extend_from_slice(&self.off.to_be_bytes());
        out.push(self.flags);
        out.extend_from_slice(&self.bytes);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (&tag, rest) = bytes.split_first().ok_or_else(short)?;
        if tag != OUTPUT {
            return Err(Error::BadFrame("not output".into()));
        }
        let (stream, rest) = rest.split_first_chunk::<4>().ok_or_else(short)?;
        let (off, rest) = rest.split_first_chunk::<8>().ok_or_else(short)?;
        let (&flags, body) = rest.split_first().ok_or_else(short)?;
        if body.len() > MAX_OUTPUT_CHUNK {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            stream: u32::from_be_bytes(*stream),
            off: u64::from_be_bytes(*off),
            flags,
            bytes: body.to_vec(),
        })
    }
}

/// One frame of typed keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub stream: u32,
    pub seq: u32,
    pub bytes: Vec<u8>,
}

impl Input {
    pub fn encode(&self) -> Result<Vec<u8>> {
        check_input(&self.bytes)?;
        let mut out = Vec::with_capacity(INPUT_HEADER.saturating_add(self.bytes.len()));
        out.push(INPUT);
        out.extend_from_slice(&self.stream.to_be_bytes());
        out.extend_from_slice(&self.seq.to_be_bytes());
        out.extend_from_slice(&self.bytes);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let (&tag, rest) = bytes.split_first().ok_or_else(short)?;
        if tag != INPUT {
            return Err(Error::BadFrame("not input".into()));
        }
        let (stream, rest) = rest.split_first_chunk::<4>().ok_or_else(short)?;
        let (seq, body) = rest.split_first_chunk::<4>().ok_or_else(short)?;
        check_input(body)?;
        Ok(Self {
            stream: u32::from_be_bytes(*stream),
            seq: u32::from_be_bytes(*seq),
            bytes: body.to_vec(),
        })
    }
}

fn check_input(bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() {
        return Err(Error::Invalid("empty input".into()));
    }
    if bytes.len() > MAX_INPUT {
        return Err(Error::TooLarge);
    }
    Ok(())
}

fn short() -> Error {
    Error::BadFrame("short terminal frame".into())
}
