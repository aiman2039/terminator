//! IPC between daemon generations for phone access (`remote-relay-v1`).
//! The active generation holds the relay socket and forwards operations to
//! the generation that owns a session, notice or stream.
use serde::{Deserialize, Serialize};
use terminator_relay_proto::app::{NoticeItem, PhoneOp, Response};

/// The phone and Noise session that sent an operation.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GatewayCaller {
    pub peer: [u8; 16],
    pub device: String,
    pub h: Vec<u8>,
    /// Device name for an even notice operation, when the gateway has it.
    #[serde(default)]
    pub name: String,
}

/// One call from the active generation to a session owner.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GatewayCall {
    pub caller: GatewayCaller,
    pub include_text: bool,
    pub terminal: bool,
    pub room: String,
    pub now_ms: u64,
    /// Wall-clock deadline for a review operation; 0 means no deadline.
    #[serde(default)]
    pub deadline_ms: u64,
    #[serde(default)]
    pub preferred_stream: Option<u32>,
    pub op: GatewayOp,
}

/// What the active generation asks an owner to do.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GatewayOp {
    Phone {
        id: u64,
        op: PhoneOp,
    },
    Input {
        plain: Vec<u8>,
    },
    Tick,
    Stop {
        device: Option<String>,
    },
    PeerGone {
        peer: [u8; 16],
    },
    AllGone,
    HasStream {
        stream: u32,
    },
    /// Whether this generation owns `project` (local or SSH).
    HasProject {
        project: String,
    },
    /// Cancels one review request in one Noise session.
    ReviewCancel {
        peer: [u8; 16],
        h: Vec<u8>,
        request: u64,
    },
    /// Cancels every queued and running review job of this generation.
    ReviewCancelAll,
    /// Cancels queued and running review jobs of one device.
    ReviewCancelDevice {
        device: String,
    },
    /// A new notice raised by a draining generation, for the active owner to
    /// push before the desktop can dismiss it.
    PushNotice {
        notice: NoticeItem,
    },
}

/// One plaintext for a phone, before the active generation encrypts it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayOut {
    pub peer: [u8; 16],
    pub plain: Vec<u8>,
}

/// What an owner answers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GatewayReply {
    #[serde(default)]
    pub response: Option<Response>,
    #[serde(default)]
    pub out: Vec<GatewayOut>,
    #[serde(default)]
    pub streams: Vec<u32>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub has_stream: bool,
    #[serde(default)]
    pub has_project: bool,
}
