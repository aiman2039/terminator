//! JSON bodies of the daemon-signed control frames.

use crate::keys::{self, b64, sha256, unb64_array};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// A pairing slot may close at most 10 minutes after it is sent.
pub const MAX_PAIRING_AHEAD_MS: u64 = 10 * 60 * 1000;
/// Push `payload` (base64url text) limit.
pub const MAX_PUSH_PAYLOAD: usize = 3 * 1024;
const MAX_DEVICES: usize = 32;
const MAX_DEVICE_NAME: usize = 64;
const MAX_APNS_TOKEN_HEX: usize = 200;

/// `{"version":N,"devices":[{"id":…,"pub":…,"name":…}]}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceList {
    pub version: u64,
    pub devices: Vec<DeviceEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceEntry {
    pub id: String,
    #[serde(rename = "pub")]
    pub public_key: String,
    pub name: String,
}

impl DeviceEntry {
    /// Entry for a device public key; the id is derived from the key.
    pub fn new(public_key: &[u8], name: &str) -> Result<Self> {
        Ok(Self {
            id: keys::device_id(public_key)?,
            public_key: b64(public_key),
            name: clean_device_name(name),
        })
    }
}

/// Device name: control and invisible format/BiDi characters removed, at
/// most 64 characters.
pub fn clean_device_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && !crate::text::is_invisible(*c))
        .take(MAX_DEVICE_NAME)
        .collect()
}

impl DeviceList {
    /// Ids match keys, ids are unique, names are clean.
    pub fn validate(&self) -> Result<()> {
        if self.devices.len() > MAX_DEVICES {
            return Err(Error::Invalid("too many devices".into()));
        }
        let mut seen = std::collections::HashSet::new();
        for device in &self.devices {
            let public_key = keys::unb64(&device.public_key)?;
            if keys::device_id(&public_key)? != device.id || !seen.insert(device.id.as_str()) {
                return Err(Error::Invalid("device id does not match its key".into()));
            }
            if device.name != clean_device_name(&device.name) {
                return Err(Error::Invalid("bad device name".into()));
            }
        }
        Ok(())
    }

    /// The decoded key of a listed device.
    pub fn find_key(&self, public_key: &[u8]) -> Option<&DeviceEntry> {
        let text = b64(public_key);
        self.devices.iter().find(|device| device.public_key == text)
    }
}

/// `{"version":N,"token_hash":B64,"expires_ms":N}`, or `{"version":N}` (or
/// legacy `{}`) to close pairing. `version` grows for every signed pairing
/// frame so the relay refuses a replayed open or close.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingSlot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<u64>,
}

impl PairingSlot {
    /// Open slot for a pairing token.
    pub fn open(token: &[u8; 32], expires_ms: u64) -> Self {
        Self {
            version: None,
            token_hash: Some(b64(&sha256(token))),
            expires_ms: Some(expires_ms),
        }
    }

    /// The empty slot that closes pairing.
    pub fn closed() -> Self {
        Self::default()
    }

    /// Sets the monotonic pairing frame version.
    #[must_use]
    pub fn with_version(mut self, version: u64) -> Self {
        self.version = Some(version);
        self
    }

    pub fn is_open(&self) -> bool {
        self.token_hash.is_some()
    }

    /// Both fields or none; the hash is 32 bytes; at most 10 minutes ahead.
    pub fn validate(&self, now_ms: u64) -> Result<()> {
        match (&self.token_hash, self.expires_ms) {
            (None, None) => Ok(()),
            (Some(hash), Some(expires_ms)) => {
                unb64_array::<32>(hash)?;
                if expires_ms > now_ms.saturating_add(MAX_PAIRING_AHEAD_MS) {
                    return Err(Error::Invalid("pairing slot open too long".into()));
                }
                Ok(())
            }
            _ => Err(Error::Invalid("partial pairing slot".into())),
        }
    }

    /// Relay check of a pairing hello token: open, not expired, hash matches.
    pub fn accepts(&self, token: &[u8], now_ms: u64) -> bool {
        match (&self.token_hash, self.expires_ms) {
            (Some(hash), Some(expires_ms)) if now_ms < expires_ms => {
                ct_eq(hash.as_bytes(), b64(&sha256(token)).as_bytes())
            }
            _ => false,
        }
    }
}

/// Equality without an early exit on the first different byte.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// `{"device":ID,"apns_token":HEX,"payload":B64,"seq":N,"collapse":B64?}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRequest {
    pub device: String,
    pub apns_token: String,
    pub payload: String,
    pub seq: u64,
    /// The `apns-collapse-id` ([`crate::push::collapse_id`]). Old relays
    /// ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse: Option<String>,
}

/// APNs allows a collapse id of at most 64 bytes.
pub const MAX_COLLAPSE_ID: usize = 64;

impl PushRequest {
    pub fn validate(&self) -> Result<()> {
        unb64_array::<16>(&self.device)?;
        validate_apns_token(&self.apns_token)?;
        if self.payload.len() > MAX_PUSH_PAYLOAD {
            return Err(Error::TooLarge);
        }
        if self.seq == 0 {
            return Err(Error::Invalid("push seq starts at 1".into()));
        }
        keys::unb64(&self.payload)?;
        if let Some(collapse) = &self.collapse {
            let ok = !collapse.is_empty()
                && collapse.len() <= MAX_COLLAPSE_ID
                && collapse
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if !ok {
                return Err(Error::Invalid("bad collapse id".into()));
            }
        }
        Ok(())
    }
}

/// APNs device token: non-empty, even length, hex, at most 200 characters.
pub fn validate_apns_token(token: &str) -> Result<()> {
    let ok = !token.is_empty()
        && token.len() <= MAX_APNS_TOKEN_HEX
        && token.len().is_multiple_of(2)
        && token.bytes().all(|b| b.is_ascii_hexdigit());
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid("bad APNs token".into()))
    }
}
