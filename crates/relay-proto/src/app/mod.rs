//! Application messages: one JSON object per transport message.
//!
//! Allowlist only: list, ping (heartbeat), peek, reply (one line, at most
//! 2 KiB, control and invisible format characters removed, typed without
//! Enter, bound to notice id and state), dismiss, snooze, APNs token, and
//! allow or deny of one permission prompt (`permission-reply-v2`: one fixed
//! key, bound to the notice, the hook event, the room and the Noise session
//! hash `h` by a fresh device signature). No attach, spawn, shutdown or Enter.
// sarah-allow-file(large_file): allowlisted wire messages and validation share one protocol type set

use crate::chat::ChatTurn;
use crate::control::validate_apns_token;
use crate::review::{Payload as ReviewPayload, Scope as ReviewScope};
use crate::swarm::{SwarmBoardDetail, SwarmBoardSummary, SwarmChanges, SwarmThread};
use crate::term::{HostsInfo, Mode, Opened};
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
    /// Allow or deny for an agent without a known key map; nothing typed.
    pub const UNSUPPORTED_AGENT: &str = "unsupported_agent";
    /// The permission answer signature was missing or wrong; nothing typed.
    pub const AUTH: &str = "auth";
    /// The prompt summary is truncated; Allow is refused until reviewed locally.
    pub const TRUNCATED: &str = "truncated";
    /// The prompt has no full details, or the `details` hash of an Allow is
    /// not the hash of the open prompt; nothing typed.
    pub const DETAILS: &str = "details";
    /// Too many requests or bytes in the current budget.
    pub const LIMIT: &str = "limit";
    /// The response would exceed its byte cap.
    pub const TOO_LARGE: &str = "too_large";
    /// A request failed for a reason the phone can show in `message`.
    pub const FAILED: &str = "failed";
}

/// Old unsigned allow/deny capability. Kept for reference and legacy tests;
/// new daemons advertise [`PERMISSION_REPLY_V2`] only.
pub const PERMISSION_REPLY: &str = "permission-reply-v1";

/// Signed allow/deny capability: the phone sends a fresh Secure Enclave
/// signature over `(room_id, h, notice_id, event_seq, allow)`.
pub const PERMISSION_REPLY_V2: &str = "permission-reply-v2";

/// What the permission answer signature covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PermissionAuth<'a> {
    pub notice: &'a str,
    pub event_seq: u64,
    pub allow: bool,
}

impl PermissionAuth<'_> {
    /// `ctx("permission", room_id, h || notice 0 || event_seq BE || allow byte)`.
    #[must_use]
    pub fn message(&self, room_id: &str, handshake_hash: &[u8]) -> Vec<u8> {
        let mut bytes = handshake_hash.to_vec();
        bytes.extend_from_slice(self.notice.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&self.event_seq.to_be_bytes());
        bytes.push(u8::from(self.allow));
        crate::keys::ctx("permission", room_id, &bytes)
    }

    /// Phone side: base64url signature.
    pub fn sign(
        &self,
        signer: &dyn crate::Signer,
        room_id: &str,
        handshake_hash: &[u8],
    ) -> Result<String> {
        let message = self.message(room_id, handshake_hash);
        Ok(crate::keys::b64(&crate::keys::sign_checked(
            signer, &message,
        )?))
    }

    /// Daemon side: checks `sig` with the paired device key.
    pub fn verify(
        &self,
        public_key: &[u8],
        (room_id, handshake_hash): (&str, &[u8]),
        sig: &str,
    ) -> Result<()> {
        crate::keys::verify(
            public_key,
            &self.message(room_id, handshake_hash),
            &crate::keys::unb64(sig)?,
        )
    }
}

/// The daemon answers the lightweight `ping` heartbeat with `ok`.
pub const RELAY_PING: &str = "relay-ping-v1";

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
    /// Lightweight heartbeat; the answer is `ok` with no items.
    Ping,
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
    /// Allow once: bound to the notice and the hook event the phone showed,
    /// with a fresh signature from the paired device key (`permission-reply-v2`).
    /// With `details` (`permission-details-v1`), `auth` signs
    /// [`DetailsAuth`](crate::permission::DetailsAuth) instead; an older
    /// daemon then refuses it as `auth`.
    Allow {
        notice: String,
        event_seq: u64,
        #[serde(default)]
        auth: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        details: String,
    },
    /// The full details of one open prompt (`permission-details-v1`).
    PermissionDetails {
        notice: String,
        event_seq: u64,
    },
    /// Deny: bound like `Allow`.
    Deny {
        notice: String,
        event_seq: u64,
        #[serde(default)]
        auth: String,
    },
    /// `remote-terminal-v1` (see `term`): projects and sessions.
    HostsInfo,
    /// Opens a terminal stream; `auth` signs [`OpenAuth`](crate::term::OpenAuth).
    TermOpen {
        session: String,
        mode: Mode,
        #[serde(default)]
        take: bool,
        auth: String,
        open_ctr: u64,
    },
    /// Re-attaches a stream or chat of this device after a reconnect.
    Resume {
        stream: u32,
        resume: String,
        #[serde(default)]
        last_off: u64,
    },
    TermAck {
        stream: u32,
        off: u64,
    },
    TermPause {
        stream: u32,
    },
    TermUnpause {
        stream: u32,
    },
    TermClose {
        stream: u32,
    },
    TermResize {
        stream: u32,
        rows: u16,
        cols: u16,
    },
    /// Pasted text: never an added Enter (see `term::clean_paste`).
    TermPaste {
        stream: u32,
        text: String,
    },
    /// A new local shell in a project.
    TermCreate {
        project: String,
    },
    /// Adds an existing local folder as a project (`remote-project-add-v1`).
    ProjectAdd {
        path: String,
    },
    ChatOpen {
        session: String,
        auth: String,
        open_ctr: u64,
    },
    ChatClose {
        chat: u32,
    },
    /// Types `text` into the agent; Enter only with `submit`, and only
    /// while the agent is still in `state`.
    ChatSend {
        chat: u32,
        text: String,
        #[serde(default)]
        submit: bool,
        state: String,
    },
    /// `remote-review-v1` (see `review`): read-only project review.
    ReviewSummary {
        project: String,
    },
    ReviewChanges {
        project: String,
        scope: ReviewScope,
    },
    ReviewDiff {
        project: String,
        path: String,
        scope: ReviewScope,
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    ReviewTree {
        project: String,
        path: String,
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    ReviewSearch {
        project: String,
        query: String,
    },
    ReviewPreview {
        project: String,
        path: String,
        /// Full commit hash: read the file as it was at that commit. Empty
        /// reads the working tree file. Older daemons ignore it and answer
        /// without `preview.rev`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        rev: String,
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    ReviewHistory {
        project: String,
        path: String,
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    ReviewBlame {
        project: String,
        path: String,
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    ReviewCommit {
        project: String,
        hash: String,
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    /// Cancels one queued or running review request of this phone session.
    ReviewCancel {
        request: u64,
    },
    /// `remote-swarm-v1`: list local Agent Swarm boards (View or Control scope).
    SwarmList,
    /// `remote-swarm-v1`: read one board's config and tasks (View or Control scope).
    SwarmSnapshot {
        board: String,
    },
    /// `remote-swarm-v1`: tasks changed after `since` plus the board revision
    /// (View or Control scope). Older daemons answer `invalid`.
    SwarmChanges {
        board: String,
        #[serde(default)]
        since: u64,
    },
    /// `remote-swarm-v1`: read one task and its thread (View or Control scope).
    SwarmRead {
        board: String,
        task: String,
    },
    /// `remote-swarm-v1`: owner answers an escalated decision (Control scope only).
    SwarmDecide {
        board: String,
        task: String,
        answer: String,
        /// Fresh device signature (`remote-swarm-auth-v1`, see
        /// `swarm::write_auth`); older phones send none and are refused.
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    /// `remote-swarm-v1`: owner posts a comment in a task thread (Control scope only).
    SwarmPost {
        board: String,
        task: String,
        text: String,
        /// Fresh device signature (`remote-swarm-auth-v1`, see
        /// `swarm::write_auth`); older phones send none and are refused.
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    /// `remote-swarm-v1`: owner unblocks a blocked task (Control scope only).
    SwarmUnblock {
        board: String,
        task: String,
        #[serde(default)]
        answer: Option<String>,
        /// Fresh device signature (`remote-swarm-auth-v1`, see
        /// `swarm::write_auth`); older phones send none and are refused.
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
    /// `remote-swarm-v1`: stop a running swarm pool safely (Control scope only; never starts).
    SwarmStop {
        board: String,
        /// Fresh device signature (`remote-swarm-auth-v1`, see
        /// `swarm::write_auth`); older phones send none and are refused.
        #[serde(default)]
        auth: String,
        #[serde(default)]
        open_ctr: u64,
    },
}

/// Removes control characters and invisible format/BiDi characters
/// (newlines included); refuses an empty or over-2-KiB result.
pub fn clean_reply(text: &str) -> Result<String> {
    let clean = crate::text::remove_control_and_invisible(text);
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
            PhoneOp::List | PhoneOp::Ping => {}
            PhoneOp::Peek { notice }
            | PhoneOp::Dismiss { notice }
            | PhoneOp::PermissionDetails { notice, .. } => {
                check_field(notice, MAX_NOTICE_ID, "notice")?;
            }
            PhoneOp::Allow {
                notice,
                auth,
                details,
                ..
            } => {
                check_field(notice, MAX_NOTICE_ID, "notice")?;
                check_field(auth, 128, "auth")?;
                crate::permission::check_hash(details)?;
            }
            PhoneOp::Deny { notice, auth, .. } => {
                check_field(notice, MAX_NOTICE_ID, "notice")?;
                check_field(auth, 128, "auth")?;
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
            op @ (PhoneOp::SwarmList
            | PhoneOp::SwarmSnapshot { .. }
            | PhoneOp::SwarmChanges { .. }
            | PhoneOp::SwarmRead { .. }
            | PhoneOp::SwarmDecide { .. }
            | PhoneOp::SwarmPost { .. }
            | PhoneOp::SwarmUnblock { .. }
            | PhoneOp::SwarmStop { .. }) => crate::swarm::validate(op)?,
            other => {
                crate::review::validate(other)?;
                crate::term::validate(other)?;
            }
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
    /// The project id, for routing to review (only with terminal access on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub state: String,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The one open permission prompt of this notice, from hook input only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<Permission>,
    /// The terminal session id, only with terminal access on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A permission prompt the phone may answer with Allow once or Deny.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    /// The tool name the agent reported (may be empty).
    #[serde(default)]
    pub tool: String,
    /// A short line from the tool input: a command, a file or a URL.
    #[serde(default)]
    pub summary: String,
    /// The hook event that opened the prompt; `allow`/`deny` echo it.
    pub event_seq: u64,
    /// The tool name or summary was cut at its display limit. The phone
    /// warns, and the daemon refuses Allow while this is true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// `permission_details` can show the whole call, so an Allow with their
    /// hash is possible even while `truncated` is true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub details: bool,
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
    /// `list` result: capabilities, as in the `notices` event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<String>>,
    /// `hosts_info` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosts: Option<Box<HostsInfo>>,
    /// `term_open`, `chat_open` and `resume` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<Box<Opened>>,
    /// Internal gateway marker: the final response follows from the writer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deferred: Option<bool>,
    /// `remote-review-v1` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Box<ReviewPayload>>,
    /// Human-readable reason for a failed request, never typed text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `swarm_list` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_boards: Option<Vec<SwarmBoardSummary>>,
    /// `swarm_snapshot` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_board: Option<Box<SwarmBoardDetail>>,
    /// `swarm_read` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_thread: Option<Box<SwarmThread>>,
    /// `swarm_changes` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_changes: Option<Box<SwarmChanges>>,
    /// `permission_details` result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Box<crate::permission::Details>>,
}

impl Response {
    pub fn ok(id: u64) -> Self {
        Self {
            id,
            ok: true,
            error: None,
            items: None,
            screen: None,
            capabilities: None,
            hosts: None,
            opened: None,
            deferred: None,
            review: None,
            message: None,
            swarm_boards: None,
            swarm_board: None,
            swarm_thread: None,
            swarm_changes: None,
            details: None,
        }
    }

    pub fn error(id: u64, code: &str) -> Self {
        Self {
            ok: false,
            error: Some(code.to_owned()),
            ..Self::ok(id)
        }
    }

    pub fn failed(id: u64, code: &str, message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::error(id, code)
        }
    }

    pub fn with_review(id: u64, review: ReviewPayload) -> Self {
        Self {
            review: Some(Box::new(review)),
            ..Self::ok(id)
        }
    }
}

/// Unsolicited daemon → phone messages, tagged by `op`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DaemonEvent {
    /// The notice list changed.
    Notices {
        items: Vec<NoticeItem>,
        /// Capabilities of the daemon, such as [`PERMISSION_REPLY`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        capabilities: Vec<String>,
    },
    /// Sent once after Approve: this device's push key (base64url, 32 bytes).
    Paired {
        push_key: String,
    },
    /// Sent when the desktop rejects or cancels pairing.
    PairingRejected,
    /// The terminal size changed (`size_owner`: desktop, phone or none).
    TermSize {
        stream: u32,
        rows: u16,
        cols: u16,
        size_owner: String,
    },
    /// The stream's mode changed (another phone took control).
    TermMode {
        stream: u32,
        mode: Mode,
    },
    /// The stream ended; see `term::end_reason`.
    TermEnd {
        stream: u32,
        reason: String,
    },
    /// New or changed chat turns; the phone replaces turns by `index`.
    /// `first` is the oldest index the daemon keeps.
    ChatTurns {
        chat: u32,
        turns: Vec<ChatTurn>,
        first: u64,
        /// Explicit null means the agent has no state now; an old daemon
        /// omitted this field when there was no state.
        #[serde(default)]
        agent_state: Option<String>,
    },
    ChatEnd {
        chat: u32,
        reason: String,
    },
    /// The answer to `term_create`, when the session is made.
    TermCreated {
        request: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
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
