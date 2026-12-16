//! iPhone terminal access (`remote-terminal-v1`): two opt-ins, the
//! computer switch (`Options::terminal`) and a per-device [`Scope`]. The
//! daemon checks both on every terminal and chat operation.
use serde::{Deserialize, Serialize};

/// The daemon serves terminal and chat streams to paired phones.
pub const CAPABILITY: &str = "remote-terminal-v1";

/// What one paired device may do. Notices only by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// The phone page allowlist: notices, reply, Allow/Deny.
    #[default]
    Notices,
    /// Also terminals and agent chats, read only.
    View,
    /// Also typed keys, paste, new terminals, resize and the chat composer.
    Control,
}

impl Scope {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Notices => "Notices only",
            Self::View => "View",
            Self::Control => "Full control",
        }
    }

    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::Notices => "notices",
            Self::View => "view",
            Self::Control => "control",
        }
    }
}

/// A phone stream open now: a terminal or an agent chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// The paired device id.
    pub device: String,
    /// The device name.
    pub name: String,
    pub session: String,
    /// `view`, `control` or `chat`.
    pub mode: String,
    /// Unix seconds.
    pub since: u64,
}

/// One line of `relay-audit.log`, without typed or chat text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// Unix seconds.
    pub at: u64,
    /// The device id, empty for the desktop.
    #[serde(default)]
    pub device: String,
    /// What happened, such as `term_open` or `refused`.
    pub event: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    /// Mode, scope, reason or byte count.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}
