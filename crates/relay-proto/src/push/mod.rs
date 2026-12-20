//! Encrypted push payloads.
//!
//! ChaCha20-Poly1305, key = device push key, nonce = 4 zero bytes || `seq` (u64
//! big endian), AAD = `ctx("push", room_id, device_id)`. The APNs `c` field is
//! `base64url(seq_be8 || ciphertext)`: the extension needs `seq` for the nonce.

use crate::control::MAX_PUSH_PAYLOAD;
use crate::keys::{b64, ctx, unb64};
use crate::{Error, Result};
use chacha20poly1305::aead::{Aead as _, KeyInit as _, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use serde::{Deserialize, Serialize};

/// Decrypted alert. `body` only with the notice-text opt-in. Every field but
/// `title` is optional: old apps decode `notice` as optional and ignore the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushAlert {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The notice id, for notice pushes only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    /// One of [`kind`]'s values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Grouping key: a session id, `board:<id>` or `board:<id>/task:<key>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Swarm board id, for routing a tap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// Swarm task key, for routing a tap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Terminal session id, for routing a tap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Permission prompts answerable on this computer now (app icon badge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<u32>,
}

/// `PushAlert::kind` values.
pub mod kind {
    /// An agent waits for input or a permission answer.
    pub const NEEDS_YOU: &str = "needs_you";
    /// A swarm task waits for a decision.
    pub const WORKER_BLOCKED: &str = "worker_blocked";
    /// An agent turn completed or failed.
    pub const TURN_FINISHED: &str = "turn_finished";
    /// A swarm board ended.
    pub const SWARM_FINISHED: &str = "swarm_finished";
}

/// Bytes of the HMAC kept in a collapse id (base64url: 22 characters).
pub const COLLAPSE_BYTES: usize = 16;

/// The APNs collapse id of a push thread:
/// `base64url(HMAC-SHA256(push key, "collapse" || thread)[..16])`. Neither the
/// relay nor Apple can read the thread from it, and it differs per device.
pub fn collapse_id(key: &[u8; 32], thread: &str) -> Result<String> {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(key).map_err(|_| Error::BadKey)?;
    mac.update(b"collapse");
    mac.update(thread.as_bytes());
    let full = mac.finalize().into_bytes();
    let short = full.get(..COLLAPSE_BYTES).ok_or(Error::BadKey)?;
    Ok(b64(short))
}

fn nonce(seq: u64) -> Nonce {
    let mut bytes = [0u8; 12];
    for (slot, byte) in bytes.iter_mut().skip(4).zip(seq.to_be_bytes()) {
        *slot = byte;
    }
    Nonce::from(bytes)
}

/// One device's push channel: its key and the AAD parts.
#[derive(Clone, Copy)]
pub struct PushTarget<'a> {
    pub key: &'a [u8; 32],
    pub room_id: &'a str,
    pub device_id: &'a str,
}

impl std::fmt::Debug for PushTarget<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushTarget")
            .field("room_id", &self.room_id)
            .field("device_id", &self.device_id)
            .finish_non_exhaustive()
    }
}

impl PushTarget<'_> {
    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new(self.key.into())
    }

    fn aad(&self) -> Vec<u8> {
        ctx("push", self.room_id, self.device_id.as_bytes())
    }
}

/// Encrypts an alert; returns the base64url `payload` for the push request.
pub fn seal(target: PushTarget<'_>, seq: u64, alert: &PushAlert) -> Result<String> {
    if seq == 0 {
        return Err(Error::Invalid("push seq starts at 1".into()));
    }
    let cipher = target.cipher();
    let aad = target.aad();
    let plaintext = serde_json::to_vec(alert)?;
    let sealed = cipher
        .encrypt(
            &nonce(seq),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Invalid("push encrypt".into()))?;
    let mut out = seq.to_be_bytes().to_vec();
    out.extend_from_slice(&sealed);
    let text = b64(&out);
    if text.len() > MAX_PUSH_PAYLOAD {
        return Err(Error::TooLarge);
    }
    Ok(text)
}

/// Decrypts a payload. Does not check replay; see [`ReplayWindow`].
pub fn open(target: PushTarget<'_>, payload: &str) -> Result<(u64, PushAlert)> {
    if payload.len() > MAX_PUSH_PAYLOAD {
        return Err(Error::TooLarge);
    }
    let bytes = unb64(payload)?;
    let (seq, sealed) = bytes
        .split_first_chunk::<8>()
        .ok_or_else(|| Error::BadFrame("short push payload".into()))?;
    let seq = u64::from_be_bytes(*seq);
    if seq == 0 {
        return Err(Error::Invalid("push seq starts at 1".into()));
    }
    let cipher = target.cipher();
    let aad = target.aad();
    let plaintext = cipher
        .decrypt(
            &nonce(seq),
            Payload {
                msg: sealed,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Decrypt)?;
    Ok((seq, serde_json::from_slice(&plaintext)?))
}

/// Sliding window of the last 64 `seq` values. Persist `highest` and `mask`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplayWindow {
    pub highest: u64,
    /// Bit `n` set: `highest - n` was seen.
    pub mask: u64,
}

impl ReplayWindow {
    /// Records `seq`; fails for 0, a seen value or one older than the window.
    pub fn accept(&mut self, seq: u64) -> Result<()> {
        if seq == 0 {
            return Err(Error::Replay);
        }
        if let Some(ahead) = seq.checked_sub(self.highest).filter(|ahead| *ahead > 0) {
            let shift = u32::try_from(ahead).unwrap_or(u32::MAX);
            self.mask = self.mask.checked_shl(shift).unwrap_or(0) | 1;
            self.highest = seq;
            return Ok(());
        }
        let behind = self.highest.checked_sub(seq).ok_or(Error::Replay)?;
        let bit = u32::try_from(behind)
            .ok()
            .and_then(|behind| 1u64.checked_shl(behind))
            .ok_or(Error::Replay)?;
        if self.mask & bit != 0 {
            return Err(Error::Replay);
        }
        self.mask |= bit;
        Ok(())
    }
}

/// Decrypts, then records `seq` in `window` (only after the tag checks).
pub fn open_checked(
    target: PushTarget<'_>,
    payload: &str,
    window: &mut ReplayWindow,
) -> Result<(u64, PushAlert)> {
    let (seq, alert) = open(target, payload)?;
    window.accept(seq)?;
    Ok((seq, alert))
}
