//! Types shared between the phone operations and the relay engine.
use std::sync::Arc;
use terminator_core::AgentState;
use terminator_relay_proto::app::{NoticeItem, PERMISSION_REPLY_V2, RELAY_PING};
use terminator_relay_proto::permission::{self, Details};

use crate::remote_reply::api::Refusal;
use crate::server::Shared;

/// Why an allow or deny was refused.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PromptRefusal {
    NotFound,
    /// The prompt may have closed or changed: nothing was typed.
    Stale,
    /// No key map for this agent: nothing was typed.
    UnsupportedAgent,
    /// Missing or bad fresh device signature.
    Auth,
    /// Allow of a truncated summary needs local review; nothing was typed.
    Truncated,
    /// No full details, or an Allow of other details; nothing was typed.
    Details,
    /// The owner of the notice cannot do this operation.
    Unsupported,
}

impl From<Refusal> for PromptRefusal {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::NotFound => Self::NotFound,
            Refusal::Stale => Self::Stale,
        }
    }
}

/// How a notice operation with a terminal write was handled.
pub(super) enum PermissionReply {
    /// Already typed, or refused, in this answer.
    Done,
    /// Queued: the final response follows from the writer thread.
    Deferred,
}

/// One answer to a permission prompt.
pub(super) struct Answer<'a> {
    pub notice: &'a str,
    pub event_seq: u64,
    pub allow: bool,
    /// The fresh device signature over room, handshake hash, notice, event
    /// sequence and allow (`permission-reply-v2`).
    pub auth: &'a str,
    /// The hash of the full details the phone showed with this Allow
    /// (`permission-details-v1`); `auth` then signs it.
    pub details: Option<[u8; 32]>,
    /// The paired device id, for revoke cancellation.
    pub device_id: &'a str,
    /// The paired iPhone's name, for the inbox.
    pub device: &'a str,
    /// The relay peer of the phone that waits for the response.
    pub peer: [u8; 16],
    pub request: u64,
}

/// What the relay client may read and do in the daemon.
pub(super) trait Host {
    fn notices(
        &self,
        include_text: bool,
        terminal: bool,
        caller: Option<&super::ops::Caller<'_>>,
    ) -> Vec<NoticeItem>;
    fn peek(&self, notice: &str, caller: &super::ops::Caller<'_>) -> Result<String, Refusal>;
    /// Types `text` without Enter, only while the notice is still open in
    /// state `seen` and its agent still waits.
    #[expect(
        clippy::too_many_arguments,
        reason = "host reply carries notice, seen state, text, caller and request id"
    )]
    fn reply(
        &self,
        notice: &str,
        seen: AgentState,
        text: &str,
        caller: &super::ops::Caller<'_>,
        request: u64,
    ) -> Result<PermissionReply, Refusal>;
    fn notice_action(
        &self,
        notice: &str,
        action: &str,
        caller: &super::ops::Caller<'_>,
    ) -> Result<(), Refusal>;
    /// Sends the agent's allow-once or deny key, only while the gate holds.
    fn permission(
        &self,
        answer: &Answer<'_>,
        caller: &super::ops::Caller<'_>,
    ) -> Result<PermissionReply, PromptRefusal>;
    /// Every field of the prompt the phone may answer now, on demand.
    fn permission_details(
        &self,
        notice: &str,
        event_seq: u64,
        caller: &super::ops::Caller<'_>,
    ) -> Result<Details, PromptRefusal>;
    /// The daemon, for terminal and chat streams (`remote-terminal-v1`).
    fn shared(&self) -> &Arc<Shared>;
}

/// The wire name of a state (`waiting_input`).
pub(super) fn state_name(state: AgentState) -> String {
    serde_json::to_value(state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The capabilities the phone sees with the notices; terminal access
/// only while the computer switch is on.
pub(super) fn capabilities(terminal: bool) -> Vec<String> {
    let mut out = vec![
        PERMISSION_REPLY_V2.to_owned(),
        RELAY_PING.to_owned(),
        permission::CAPABILITY.to_owned(),
    ];
    if terminal {
        out.push(terminator_relay_proto::term::CAPABILITY.to_owned());
        out.push(terminator_relay_proto::term::REFLOW_CAPABILITY.to_owned());
        out.push(terminator_relay_proto::term::PROJECT_ADD_CAPABILITY.to_owned());
        out.push(terminator_relay_proto::term::CHAT_SUBMIT_CAPABILITY.to_owned());
        out.push(terminator_relay_proto::review::CAPABILITY.to_owned());
        out.push(terminator_relay_proto::review::AUTH_CAPABILITY.to_owned());
        out.push(terminator_relay_proto::swarm::CAPABILITY.to_owned());
        out.push(terminator_relay_proto::swarm::AUTH_CAPABILITY.to_owned());
    }
    out
}

/// Notice sessions go to the phone only with terminal access on.
pub(super) fn with_sessions(mut items: Vec<NoticeItem>, terminal: bool) -> Vec<NoticeItem> {
    if !terminal {
        for item in &mut items {
            item.session = None;
            item.project_id = None;
        }
    }
    items
}
