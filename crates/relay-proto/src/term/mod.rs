//! Terminal and chat streams (`remote-terminal-v1`, `docs/PHONE_RELAY.md`).
//!
//! Off by default: the daemon serves these operations only while the
//! computer allows terminal access and the device scope allows the mode.
//! Every open carries a fresh device-key signature (Face ID) bound to the
//! Noise session (`h`) and a counter that only grows in that session.
//! Output and typed keys travel as binary transport messages
//! ([`binary`]); everything else is JSON.

pub mod binary;

use crate::app::PhoneOp;
use crate::keys::{self, b64, ctx, unb64};
use crate::{Error, Result, Signer};
use serde::{Deserialize, Serialize};

/// The daemon serves terminal and chat streams to phones.
pub const CAPABILITY: &str = "remote-terminal-v1";
/// The phone may temporarily resize a terminal to its screen and the
/// daemon restores the desktop size when the phone leaves.
pub const REFLOW_CAPABILITY: &str = "remote-terminal-reflow-v1";
/// The phone may add an existing local folder as a project.
pub const PROJECT_ADD_CAPABILITY: &str = "remote-project-add-v1";
/// `chat_send` with `submit` presses Enter in every agent state except an
/// open permission prompt and a stopped agent. Older daemons need
/// `waiting_input` or `completed`.
pub const CHAT_SUBMIT_CAPABILITY: &str = "remote-chat-submit-v1";
/// Largest typed-key payload of one input frame.
pub const MAX_INPUT: usize = 4 * 1024;
/// Largest paste.
pub const MAX_PASTE: usize = 64 * 1024;
/// Largest chat composer text.
pub const MAX_CHAT_TEXT: usize = 16 * 1024;
/// Largest project folder path.
pub const MAX_PATH: usize = 4096;
/// Largest output payload of one output frame.
pub const MAX_OUTPUT_CHUNK: usize = 32 * 1024;
/// Output bytes the daemon sends ahead of the phone's acknowledgement.
pub const ACK_WINDOW: u64 = 256 * 1024;
/// The phone acknowledges at least this often (bytes).
pub const ACK_EVERY: u64 = 64 * 1024;
/// Longest session or project id.
pub const MAX_ID: usize = 128;
/// Smallest and largest phone terminal size.
pub const MIN_ROWS: u16 = 4;
pub const MIN_COLS: u16 = 10;
pub const MAX_ROWS: u16 = 500;
pub const MAX_COLS: u16 = 1000;
/// Bracketed paste end marker; removed from every paste.
pub const PASTE_END: &str = "\x1b[201~";

/// Why a stream ended (`term_end` / `chat_end`).
pub mod end_reason {
    pub const EXITED: &str = "exited";
    pub const REVOKED: &str = "revoked";
    /// The device scope or the computer switch no longer allows it.
    pub const SCOPE: &str = "scope";
    /// Stop on the desktop.
    pub const DESKTOP_STOP: &str = "desktop_stop";
    pub const CLOSED: &str = "closed";
    /// The resume time passed or the daemon dropped the stream.
    pub const GONE: &str = "gone";
}

/// Error codes for terminal and chat operations.
pub mod error_code {
    /// The computer or device scope does not allow this.
    pub const FORBIDDEN: &str = "forbidden";
    /// The open signature or counter is wrong.
    pub const AUTH: &str = "auth";
    /// Another phone controls the session; send `take: true` to take it.
    pub const BUSY: &str = "busy";
    /// Too many streams or requests.
    pub const LIMIT: &str = "limit";
    /// A desktop holds the size.
    pub const SIZE_OWNED: &str = "size_owned";
    /// No chat for this session (no hook-reported id, or a remote agent).
    pub const NO_CHAT: &str = "no_chat";
}

/// What an open asks for. A chat is always `View`; composer sends need
/// the `Control` scope at send time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    View,
    Control,
}

impl Mode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Control => "control",
        }
    }
}

/// What the open signature covers.
#[derive(Debug, Clone, Copy)]
pub struct OpenAuth<'a> {
    /// `"term"` or `"chat"`.
    pub kind: &'a str,
    pub session: &'a str,
    pub mode: Mode,
    pub open_ctr: u64,
}

impl OpenAuth<'_> {
    /// `ctx("term", room_id, h || kind 0 session 0 mode 0 || open_ctr BE)`.
    #[must_use]
    pub fn message(&self, room_id: &str, handshake_hash: &[u8]) -> Vec<u8> {
        let mut bytes = handshake_hash.to_vec();
        for part in [self.kind, self.session, self.mode.as_str()] {
            bytes.extend_from_slice(part.as_bytes());
            bytes.push(0);
        }
        bytes.extend_from_slice(&self.open_ctr.to_be_bytes());
        ctx("term", room_id, &bytes)
    }

    /// The phone side: base64url signature (Face ID on the iPhone).
    pub fn sign(
        &self,
        signer: &dyn Signer,
        room_id: &str,
        handshake_hash: &[u8],
    ) -> Result<String> {
        let message = self.message(room_id, handshake_hash);
        Ok(b64(&keys::sign_checked(signer, &message)?))
    }

    /// The daemon side: checks `sig` with the paired device key.
    pub fn verify(
        &self,
        public_key: &[u8],
        (room_id, handshake_hash): (&str, &[u8]),
        sig: &str,
    ) -> Result<()> {
        let message = self.message(room_id, handshake_hash);
        keys::verify(public_key, &message, &unb64(sig)?)
    }
}

/// Checks an id (session, project): not empty, short, no control characters.
pub fn check_id(value: &str, what: &str) -> Result<()> {
    if value.is_empty() || value.len() > MAX_ID || value.chars().any(char::is_control) {
        return Err(Error::Invalid(format!("bad {what}")));
    }
    Ok(())
}

/// Checks a local project folder path: not empty, bounded, no control
/// characters.
pub fn check_path(path: &str) -> Result<()> {
    if path.is_empty() || path.len() > MAX_PATH || path.chars().any(char::is_control) {
        return Err(Error::Invalid("bad path".into()));
    }
    Ok(())
}

/// Checks a phone terminal size.
pub fn check_size(rows: u16, cols: u16) -> Result<()> {
    if (MIN_ROWS..=MAX_ROWS).contains(&rows) && (MIN_COLS..=MAX_COLS).contains(&cols) {
        Ok(())
    } else {
        Err(Error::Invalid("bad size".into()))
    }
}

/// Paste text as it reaches the terminal: control characters other than
/// line ends and tab removed (so no escape and no end-of-paste marker),
/// never an added Enter. Refuses empty or over [`MAX_PASTE`] text.
pub fn clean_paste(text: &str) -> Result<String> {
    let clean: String = text
        .replace(PASTE_END, "")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        .collect();
    if clean.is_empty() {
        return Err(Error::Invalid("empty paste".into()));
    }
    if clean.len() > MAX_PASTE {
        return Err(Error::TooLarge);
    }
    Ok(clean)
}

/// Chat composer text: like [`clean_paste`], at most [`MAX_CHAT_TEXT`],
/// carriage returns removed, not blank.
pub fn clean_chat(text: &str) -> Result<String> {
    let clean: String = clean_paste(text)?.chars().filter(|c| *c != '\r').collect();
    if clean.trim().is_empty() {
        return Err(Error::Invalid("empty message".into()));
    }
    if clean.len() > MAX_CHAT_TEXT {
        return Err(Error::TooLarge);
    }
    Ok(clean)
}

/// Checks the terminal and chat operations and cleans their text.
pub fn validate(op: &mut PhoneOp) -> Result<()> {
    match op {
        PhoneOp::TermOpen { session, auth, .. } | PhoneOp::ChatOpen { session, auth, .. } => {
            check_id(session, "session")?;
            check_id(auth, "auth")?;
        }
        PhoneOp::Resume { resume, .. } => check_id(resume, "resume")?,
        PhoneOp::TermResize { rows, cols, .. } => check_size(*rows, *cols)?,
        PhoneOp::TermPaste { text, .. } => *text = clean_paste(text)?,
        PhoneOp::TermCreate { project } => check_id(project, "project")?,
        PhoneOp::ProjectAdd { path } => check_path(path)?,
        PhoneOp::ChatSend { text, state, .. } => {
            check_id(state, "state")?;
            *text = clean_chat(text)?;
        }
        _ => {}
    }
    Ok(())
}

/// True when `text` has more than one line (the phone confirms these).
#[must_use]
pub fn multi_line(text: &str) -> bool {
    text.trim_end_matches(['\n', '\r']).contains(['\n', '\r'])
}

/// A project the phone may open a terminal in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub id: String,
    pub name: String,
    /// An SSH project: no chat.
    #[serde(default)]
    pub remote: bool,
    /// A local project whose folder is missing on the computer.
    #[serde(default)]
    pub missing: bool,
}

/// A daemon session as the phone lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub project: String,
    pub label: String,
    /// `shell`, `editor` or `agent`. Editors are view only.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_state: Option<String>,
    pub live: bool,
    pub rows: u16,
    pub cols: u16,
    /// A desktop pane is attached: it owns the size.
    #[serde(default)]
    pub desktop_attached: bool,
    /// A chat can open (a hook-reported conversation of Claude Code or Codex).
    #[serde(default)]
    pub chat: bool,
    /// The name of the phone that controls it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<String>,
    /// One display line: the agent's current step, else the last non-empty
    /// terminal screen line. Only for View or Full control devices; absent
    /// on older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// Unix seconds of the last output or agent state change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
}

/// `hosts_info` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostsInfo {
    pub projects: Vec<ProjectInfo>,
    pub sessions: Vec<SessionInfo>,
    /// This device's scope: `notices`, `view` or `control`.
    pub scope: String,
    /// Agent turns completed since local midnight on the computer; absent
    /// on older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_today: Option<u32>,
}

/// Who sets the terminal size.
pub mod size_owner {
    pub const DESKTOP: &str = "desktop";
    pub const PHONE: &str = "phone";
    pub const NONE: &str = "none";
}

/// `term_open`, `chat_open` and `resume` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    pub stream: u32,
    /// Token for `resume` after a reconnect (120 s).
    pub resume: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default)]
    pub rows: u16,
    #[serde(default)]
    pub cols: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_owner: Option<String>,
    /// Chat: the agent kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[cfg(test)]
mod tests;
