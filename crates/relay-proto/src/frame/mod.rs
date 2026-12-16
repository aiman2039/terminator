//! Binary data frames: `kind (1 byte) || peer (16 bytes) || body`, at most 64 KiB.

use crate::{Error, Result};

/// Largest whole frame.
pub const MAX_FRAME: usize = 64 * 1024;
/// Header: kind and peer.
pub const HEADER_LEN: usize = 17;
/// Largest body.
pub const MAX_BODY: usize = MAX_FRAME - HEADER_LEN;

/// Frame kind byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// Opaque end-to-end bytes.
    Data,
    /// Peer state; body `0` offline or `1` online (relay to client only).
    PeerState,
}

impl FrameKind {
    pub fn byte(self) -> u8 {
        match self {
            Self::Data => 1,
            Self::PeerState => 2,
        }
    }

    pub fn from_byte(byte: u8) -> Result<Self> {
        match byte {
            1 => Ok(Self::Data),
            2 => Ok(Self::PeerState),
            other => Err(Error::BadFrame(format!("unknown kind {other}"))),
        }
    }
}

/// A decoded data frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFrame {
    pub kind: FrameKind,
    pub peer: [u8; 16],
    pub body: Vec<u8>,
}

impl DataFrame {
    pub fn data(peer: [u8; 16], body: Vec<u8>) -> Self {
        Self {
            kind: FrameKind::Data,
            peer,
            body,
        }
    }

    /// Wire bytes. Fails when the frame would be over 64 KiB.
    pub fn encode(&self) -> Result<Vec<u8>> {
        if self.body.len() > MAX_BODY {
            return Err(Error::TooLarge);
        }
        let mut out = Vec::with_capacity(HEADER_LEN.saturating_add(self.body.len()));
        out.push(self.kind.byte());
        out.extend_from_slice(&self.peer);
        out.extend_from_slice(&self.body);
        Ok(out)
    }

    /// Parses wire bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_FRAME {
            return Err(Error::TooLarge);
        }
        let (&kind, rest) = bytes
            .split_first()
            .ok_or_else(|| Error::BadFrame("empty".into()))?;
        let (peer, body) = rest
            .split_first_chunk::<16>()
            .ok_or_else(|| Error::BadFrame("short header".into()))?;
        let kind = FrameKind::from_byte(kind)?;
        if kind == FrameKind::PeerState && !matches!(body, [0 | 1]) {
            return Err(Error::BadFrame("bad peer state".into()));
        }
        Ok(Self {
            kind,
            peer: *peer,
            body: body.to_vec(),
        })
    }

    /// For a peer-state frame: whether the peer is online.
    pub fn peer_online(&self) -> Option<bool> {
        (self.kind == FrameKind::PeerState).then(|| self.body.first() == Some(&1))
    }
}
