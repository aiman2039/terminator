//! End-to-end Noise session inside data frames.
//!
//! `Noise_NN_25519_ChaChaPoly_SHA256`, prologue `ctx("noise", room_id, "")`, phone
//! is the initiator. Three data frames:
//!
//! 1. phone → daemon: handshake `e`, empty payload (32 bytes).
//! 2. daemon → phone: handshake `e, ee` with empty payload (48 bytes), then in the
//!    same frame the first transport message: daemon bind `{"pub","sig"}`.
//! 3. phone → daemon (transport): device bind `{"pub","sig"[,"name","mac"]}`.
//!
//! Both binds sign `ctx("bind", room_id, h)` with `h` the final handshake hash.
//! The daemon bind follows the handshake message and is not its Noise payload,
//! because `h` is final only after message 2: a signature inside the payload
//! could cover only the phone's ephemeral key, and a relay in the middle could
//! swap the daemon's ephemeral key under it.

use crate::frame::MAX_BODY;
use crate::keys::{self, b64, ctx, unb64};
use crate::{Error, Result, Signer};
use serde::{Deserialize, Serialize};

mod daemon;
mod phone;
pub use daemon::{DaemonHandshake, DeviceBind, Expect};
pub use phone::{PairingProof, PhoneHandshake};

/// Noise protocol name.
pub const NOISE_PARAMS: &str = "Noise_NN_25519_ChaChaPoly_SHA256";
const TAG_LEN: usize = 16;
/// Length of the Noise part of message 2: `e` (32) and the empty payload tag (16).
pub const MESSAGE2_HANDSHAKE_LEN: usize = 48;
/// Largest plaintext that still fits one data frame after encryption.
pub const MAX_PLAINTEXT: usize = MAX_BODY - TAG_LEN;

/// Bind payload JSON. `name` and `mac` only in the phone's bind while pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindPayload {
    #[serde(rename = "pub")]
    pub public_key: String,
    pub sig: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
}

impl BindPayload {
    /// Signs `ctx("bind", room_id, h)`.
    pub fn sign(signer: &dyn Signer, room_id: &str, handshake_hash: &[u8]) -> Result<Self> {
        Ok(Self {
            public_key: b64(&keys::signer_public_key(signer)?),
            sig: b64(&keys::sign_checked(
                signer,
                &ctx("bind", room_id, handshake_hash),
            )?),
            name: None,
            mac: None,
        })
    }

    /// Checks the signature and returns the decoded public key.
    pub fn verify(&self, room_id: &str, handshake_hash: &[u8]) -> Result<Vec<u8>> {
        let public_key = unb64(&self.public_key)?;
        keys::verify(
            &public_key,
            &ctx("bind", room_id, handshake_hash),
            &unb64(&self.sig)?,
        )?;
        Ok(public_key)
    }
}

pub(crate) fn builder_state(room_id: &str, initiator: bool) -> Result<snow::HandshakeState> {
    let params: snow::params::NoiseParams = NOISE_PARAMS.parse()?;
    let prologue = ctx("noise", room_id, b"");
    let builder = snow::Builder::new(params).prologue(&prologue)?;
    Ok(if initiator {
        builder.build_initiator()?
    } else {
        builder.build_responder()?
    })
}

/// An established session: encrypts and decrypts one application message per
/// transport message, in order.
pub struct Transport {
    inner: snow::TransportState,
    handshake_hash: Vec<u8>,
    room_id: String,
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transport")
            .field("room_id", &self.room_id)
            .finish_non_exhaustive()
    }
}

impl Transport {
    pub(crate) fn from_handshake(state: snow::HandshakeState, room_id: &str) -> Result<Self> {
        let handshake_hash = state.get_handshake_hash().to_vec();
        Ok(Self {
            inner: state.into_transport_mode()?,
            handshake_hash,
            room_id: room_id.to_owned(),
        })
    }

    /// The final handshake hash `h`.
    pub fn handshake_hash(&self) -> &[u8] {
        &self.handshake_hash
    }

    pub fn room_id(&self) -> &str {
        &self.room_id
    }

    /// 6-digit pairing code for this session.
    pub fn sas(&self) -> String {
        crate::pairing::sas(&self.room_id, &self.handshake_hash)
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        if plaintext.len() > MAX_PLAINTEXT {
            return Err(Error::TooLarge);
        }
        let mut out = vec![0u8; plaintext.len().saturating_add(TAG_LEN)];
        let len = self.inner.write_message(plaintext, &mut out)?;
        out.truncate(len);
        Ok(out)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        if ciphertext.len() > MAX_BODY {
            return Err(Error::TooLarge);
        }
        let mut out = vec![0u8; ciphertext.len()];
        let len = self
            .inner
            .read_message(ciphertext, &mut out)
            .map_err(|_| Error::Decrypt)?;
        out.truncate(len);
        Ok(out)
    }

    pub(crate) fn encrypt_json<T: Serialize>(&mut self, value: &T) -> Result<Vec<u8>> {
        self.encrypt(&serde_json::to_vec(value)?)
    }

    pub(crate) fn decrypt_json<T: for<'de> Deserialize<'de>>(
        &mut self,
        ciphertext: &[u8],
    ) -> Result<T> {
        Ok(serde_json::from_slice(&self.decrypt(ciphertext)?)?)
    }
}
