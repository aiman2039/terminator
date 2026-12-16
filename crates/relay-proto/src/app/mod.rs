//! Application messages: one JSON object per transport message.
//!
//! Allowlist only: list, peek, reply (one line, at most 2 KiB, control
//! characters removed, typed without Enter, bound to notice id and state),
//! dismiss, snooze, APNs token. No attach, spawn, shutdown or Enter.

use crate::control::validate_apns_token;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// Largest reply text in bytes, after control characters are removed.
pub const MAX_REPLY: usize = 2 * 1024;
const MAX_NOTICE_ID: usize = 128;
const MAX_STATE: usize = 64;
const MAX_SNOOZE_MINUTES: u32 = 7 * 24 * 60;

/// Response error codes the daemon uses.
pub mod error_code {
    /// The notice changed state; nothing was typed.
    pub const STALE: &str = "stale";
    pub const NOT_FOUND: &str = "not_found";
    pub const INVALID: &str = "invalid";
    pub const UNSUPPORTED: &str = "unsupported";
}

/// Phone → daemon request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneRequest {
    pub id: u64,
    #[serde(flatten)]
    pub op: PhoneOp,
}

/// The allowlisted operations, tagged by `op`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PhoneOp {
    List,
    Peek {
        notice: String,
    },
    Reply {
        notice: String,
        state: String,
        text: String,
    },
    Dismiss {
        notice: String,
    },
    Snooze {
        notice: String,
        minutes: u32,
    },
    Apns {
        token: String,
    },
}

/// Removes control characters (newlines included); refuses an empty or
/// over-2-KiB result.
pub fn clean_reply(text: &str) -> Result<String> {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    if clean.trim().is_empty() {
        return Err(Error::Invalid("empty reply".into()));
    }
    if clean.len() > MAX_REPLY {
        return Err(Error::TooLarge);
    }
    Ok(clean)
}

fn check_field(value: &str, max: usize, what: &str) -> Result<()> {
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(Error::Invalid(format!("bad {what}")));
    }
    Ok(())
}

impl PhoneRequest {
    /// Checks every field and cleans the reply text.
    pub fn validated(mut self) -> Result<Self> {
        match &mut self.op {
            PhoneOp::List => {}
            PhoneOp::Peek { notice } | PhoneOp::Dismiss { notice } => {
                check_field(notice, MAX_NOTICE_ID, "notice")?;
            }
            PhoneOp::Reply {
                notice,
                state,
                text,
            } => {
                check_field(notice, MAX_NOTICE_ID, "notice")?;
                check_field(state, MAX_STATE, "state")?;
                *text = clean_reply(text)?;
            }
            PhoneOp::Snooze { notice, minutes } => {
                check_field(notice, MAX_NOTICE_ID, "notice")?;
                if *minutes == 0 || *minutes > MAX_SNOOZE_MINUTES {
                    return Err(Error::Invalid("bad snooze".into()));
                }
            }
            // An empty token stops pushes to this device.
            PhoneOp::Apns { token } if token.is_empty() => {}
            PhoneOp::Apns { token } => validate_apns_token(token)?,
        }
        Ok(self)
    }

    /// Validated JSON bytes.
    pub fn encode(self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.validated()?)?)
    }

    /// Parses and validates JSON bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice::<Self>(bytes)?.validated()
    }
}

/// One notice as the phone shows it. `text` only with the notice-text opt-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeItem {
    pub id: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub project: String,
    pub state: String,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `{"id":N,"ok":true,…}` or `{"id":N,"ok":false,"error":"stale"|…}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// `list` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<NoticeItem>>,
    /// `peek` result: read-only screen text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
}

impl Response {
    pub fn ok(id: u64) -> Self {
        Self {
            id,
            ok: true,
            error: None,
            items: None,
            screen: None,
        }
    }

    pub fn error(id: u64, code: &str) -> Self {
        Self {
            ok: false,
            error: Some(code.to_owned()),
            ..Self::ok(id)
        }
    }
}

/// Unsolicited daemon → phone messages, tagged by `op`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DaemonEvent {
    /// The notice list changed.
    Notices { items: Vec<NoticeItem> },
    /// Sent once after Approve: this device's push key (base64url, 32 bytes).
    Paired { push_key: String },
    /// Sent when the desktop rejects or cancels pairing.
    PairingRejected,
}

/// Any daemon → phone message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DaemonMessage {
    Event(DaemonEvent),
    Response(Response),
}

impl DaemonMessage {
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Ok(serde_json::from_slice(bytes)?)
    }
}
