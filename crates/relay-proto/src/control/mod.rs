//! Relay JSON control frames (WebSocket text frames).
//!
//! Daemon-only frames (`devices`, `pairing`, `push`) carry base64url JSON bytes
//! and a daemon signature over `ctx(kind, room_id, bytes)`, so a relay breach
//! cannot forge them. The relay verifies the same bytes.

use crate::keys::{self, b64, ctx, unb64};
use crate::{Error, Result, Signer};
use serde::{Deserialize, Serialize};

mod payloads;
pub use payloads::{
    DeviceEntry, DeviceList, MAX_PAIRING_AHEAD_MS, MAX_PUSH_PAYLOAD, PairingSlot, PushRequest,
    clean_device_name, validate_apns_token,
};

/// One JSON control frame, tagged by `t`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ControlFrame {
    Challenge {
        nonce: String,
    },
    Hello(Hello),
    Ok {
        peer_online: bool,
        /// The relay accepts the versioned pairing close frame.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pairing_version: bool,
    },
    Error {
        code: ErrorCode,
        /// `push_failed` details from the relay (older relays omit them).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Devices {
        list: String,
        sig: String,
    },
    Pairing {
        slot: String,
        sig: String,
    },
    Push {
        req: String,
        sig: String,
    },
}

/// Client hello, tagged by `role`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Hello {
    Daemon {
        #[serde(rename = "pub")]
        public_key: String,
        sig: String,
    },
    Device {
        #[serde(rename = "pub")]
        public_key: String,
        sig: String,
    },
    Pairing {
        token: String,
    },
}

/// Relay error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadSig,
    UnknownDevice,
    NoRoom,
    PairingClosed,
    RateLimited,
    TooLarge,
    BadFrame,
    /// APNs refused or failed a push request.
    PushFailed,
}

/// WebSocket close code: a new hello for the same identity replaced this socket.
pub const CLOSE_REPLACED: u16 = 4000;
/// WebSocket close code: this device was removed from the signed device list.
pub const CLOSE_REVOKED: u16 = 4001;
/// Peer id that devices see for the daemon (the relay puts the device's own id
/// in frames from the daemon; devices ignore `peer`).
pub const DAEMON_PEER: [u8; 16] = [0; 16];

impl ControlFrame {
    /// JSON text of the frame.
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// Parses one text frame.
    pub fn from_json(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }
}

/// The three daemon-signed frame kinds; the name is the `ctx` label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedKind {
    Devices,
    Pairing,
    Push,
}

impl SignedKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Devices => "devices",
            Self::Pairing => "pairing",
            Self::Push => "push",
        }
    }
}

/// A verified daemon-signed frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verified {
    Devices(DeviceList),
    Pairing(PairingSlot),
    Push(PushRequest),
}

fn signed_frame(
    kind: SignedKind,
    signer: &dyn Signer,
    room_id: &str,
    bytes: &[u8],
) -> Result<ControlFrame> {
    let sig = b64(&keys::sign_checked(
        signer,
        &ctx(kind.label(), room_id, bytes),
    )?);
    let data = b64(bytes);
    Ok(match kind {
        SignedKind::Devices => ControlFrame::Devices { list: data, sig },
        SignedKind::Pairing => ControlFrame::Pairing { slot: data, sig },
        SignedKind::Push => ControlFrame::Push { req: data, sig },
    })
}

/// Signed `devices` frame. Device ids and keys are checked first.
pub fn devices_frame(
    signer: &dyn Signer,
    room_id: &str,
    list: &DeviceList,
) -> Result<ControlFrame> {
    list.validate()?;
    signed_frame(
        SignedKind::Devices,
        signer,
        room_id,
        &serde_json::to_vec(list)?,
    )
}

/// Signed `pairing` frame. `now_ms` bounds `expires_ms` to 10 minutes ahead.
pub fn pairing_frame(
    signer: &dyn Signer,
    room_id: &str,
    slot: &PairingSlot,
    now_ms: u64,
) -> Result<ControlFrame> {
    slot.validate(now_ms)?;
    signed_frame(
        SignedKind::Pairing,
        signer,
        room_id,
        &serde_json::to_vec(slot)?,
    )
}

/// Signed `push` frame.
pub fn push_frame(signer: &dyn Signer, room_id: &str, req: &PushRequest) -> Result<ControlFrame> {
    req.validate()?;
    signed_frame(SignedKind::Push, signer, room_id, &serde_json::to_vec(req)?)
}

/// The room a daemon-signed frame must belong to.
#[derive(Debug, Clone, Copy)]
pub struct RoomKey<'a> {
    pub room_id: &'a str,
    /// The room's daemon public key (compressed SEC1).
    pub daemon_pub: &'a [u8],
}

impl RoomKey<'_> {
    fn verify_bytes(&self, kind: SignedKind, data: &str, sig: &str) -> Result<Vec<u8>> {
        let bytes = unb64(data)?;
        keys::verify(
            self.daemon_pub,
            &ctx(kind.label(), self.room_id, &bytes),
            &unb64(sig)?,
        )?;
        Ok(bytes)
    }
}

/// Verifies a daemon-signed frame against the room's daemon key and parses it.
/// `now_ms` is used for the pairing slot bound.
pub fn verify_frame(frame: &ControlFrame, room: RoomKey<'_>, now_ms: u64) -> Result<Verified> {
    match frame {
        ControlFrame::Devices { list, sig } => {
            let bytes = room.verify_bytes(SignedKind::Devices, list, sig)?;
            let list: DeviceList = serde_json::from_slice(&bytes)?;
            list.validate()?;
            Ok(Verified::Devices(list))
        }
        ControlFrame::Pairing { slot, sig } => {
            let bytes = room.verify_bytes(SignedKind::Pairing, slot, sig)?;
            let slot: PairingSlot = serde_json::from_slice(&bytes)?;
            slot.validate(now_ms)?;
            Ok(Verified::Pairing(slot))
        }
        ControlFrame::Push { req, sig } => {
            let bytes = room.verify_bytes(SignedKind::Push, req, sig)?;
            let req: PushRequest = serde_json::from_slice(&bytes)?;
            req.validate()?;
            Ok(Verified::Push(req))
        }
        _ => Err(Error::BadFrame("not a signed daemon frame".into())),
    }
}

/// Daemon or device hello: signs `ctx("auth", room_id, nonce)`.
pub fn signed_hello(
    signer: &dyn Signer,
    room_id: &str,
    nonce_b64: &str,
    daemon: bool,
) -> Result<ControlFrame> {
    let nonce = unb64(nonce_b64)?;
    let public_key = b64(&keys::signer_public_key(signer)?);
    let sig = b64(&keys::sign_checked(signer, &ctx("auth", room_id, &nonce))?);
    Ok(ControlFrame::Hello(if daemon {
        Hello::Daemon { public_key, sig }
    } else {
        Hello::Device { public_key, sig }
    }))
}

/// Pairing hello with the token derived from the QR secret.
pub fn pairing_hello(token: &[u8; 32]) -> ControlFrame {
    ControlFrame::Hello(Hello::Pairing { token: b64(token) })
}

/// Relay-side check of a daemon or device hello signature against `nonce`.
/// For a daemon it also checks that `room_id` is the hash of `pub`.
/// Returns the decoded public key.
pub fn verify_hello(hello: &Hello, room_id: &str, nonce: &[u8]) -> Result<Vec<u8>> {
    let (public_key, sig, daemon) = match hello {
        Hello::Daemon { public_key, sig } => (public_key, sig, true),
        Hello::Device { public_key, sig } => (public_key, sig, false),
        Hello::Pairing { .. } => return Err(Error::BadFrame("pairing hello is not signed".into())),
    };
    let public_key = unb64(public_key)?;
    if daemon && keys::room_id(&public_key)? != room_id {
        return Err(Error::WrongPeer);
    }
    keys::verify(&public_key, &ctx("auth", room_id, nonce), &unb64(sig)?)?;
    Ok(public_key)
}
