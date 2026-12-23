//! UniFFI exports for terminal and chat streams (`remote-terminal-v1`).
use super::{FfiResult, Foreign, NoiseError, NoiseSession, NoiseSigner};
use crate::app::PermissionAuth;
use crate::permission::{self, DetailsAuth, Field};
use crate::term::binary::{Input, Output};
use crate::term::{Mode, OpenAuth};

/// What a `term_open` or `chat_open` asks for.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OpenRequest {
    /// `term` or `chat`.
    pub kind: String,
    pub session: String,
    /// `view` or `control`; a chat is `view`.
    pub mode: String,
    pub open_ctr: u64,
}

/// One decoded output frame.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TermOutput {
    pub stream: u32,
    pub off: u64,
    pub flags: u8,
    pub bytes: Vec<u8>,
}

fn mode(mode: &str) -> FfiResult<Mode> {
    match mode {
        "view" => Ok(Mode::View),
        "control" => Ok(Mode::Control),
        other => Err(NoiseError::Protocol {
            reason: format!("bad mode {other}"),
        }),
    }
}

#[uniffi::export]
impl NoiseSession {
    /// The `auth` of a `term_open` (`kind` "term") or `chat_open` (`kind`
    /// "chat", mode "view"): a fresh device-key signature (Face ID) bound to
    /// this session's `h` and `open_ctr`.
    pub fn sign_open(
        &self,
        signer: Box<dyn NoiseSigner>,
        request: OpenRequest,
    ) -> FfiResult<String> {
        let signer = Foreign(signer);
        let auth = OpenAuth {
            kind: &request.kind,
            session: &request.session,
            mode: mode(&request.mode)?,
            open_ctr: request.open_ctr,
        };
        self.transport(|transport| {
            auth.sign(&signer, transport.room_id(), transport.handshake_hash())
        })
    }
}

/// What a signed Allow or Deny answer covers.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PermissionRequest {
    pub notice: String,
    pub event_seq: u64,
    pub allow: bool,
}

/// One signed permission answer (`permission-reply-v2`).
#[uniffi::export]
impl NoiseSession {
    /// `auth` for `allow` or `deny`: a fresh device-key signature (Face ID)
    /// bound to this session's `h`, the room, notice and hook event.
    pub fn sign_permission(
        &self,
        signer: Box<dyn NoiseSigner>,
        request: PermissionRequest,
    ) -> FfiResult<String> {
        let signer = Foreign(signer);
        let auth = PermissionAuth {
            notice: &request.notice,
            event_seq: request.event_seq,
            allow: request.allow,
        };
        self.transport(|transport| {
            auth.sign(&signer, transport.room_id(), transport.handshake_hash())
        })
    }
}

/// One field of a `permission_details` answer, exactly as received.
#[derive(Clone, uniffi::Record)]
pub struct PermissionField {
    pub name: String,
    pub value: String,
}

/// What the permission screen showed when the user tapped Allow.
#[derive(Clone, uniffi::Record)]
pub struct ShownPermission {
    pub notice: String,
    pub event_seq: u64,
    pub tool: String,
    pub fields: Vec<PermissionField>,
}

/// The `auth` and `details` of one `allow`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DetailsAnswer {
    pub auth: String,
    pub details: String,
}

/// One signed Allow with full details (`permission-details-v1`).
#[uniffi::export]
impl NoiseSession {
    /// Hashes the shown fields and signs that hash with the session, room,
    /// notice and hook event (Face ID). It refuses fields that a screen
    /// cannot show in full.
    pub fn sign_shown_permission(
        &self,
        signer: Box<dyn NoiseSigner>,
        shown: ShownPermission,
    ) -> FfiResult<DetailsAnswer> {
        let signer = Foreign(signer);
        let fields: Vec<Field> = shown
            .fields
            .into_iter()
            .map(|field| Field {
                name: field.name,
                value: field.value,
            })
            .collect();
        if !permission::showable(&shown.tool, &fields) {
            return Err(NoiseError::Protocol {
                reason: "details cannot be shown in full".into(),
            });
        }
        let details = permission::hash(&shown.tool, &fields);
        let auth = DetailsAuth {
            notice: &shown.notice,
            event_seq: shown.event_seq,
            details,
        };
        let auth = self.transport(|transport| {
            auth.sign(&signer, transport.room_id(), transport.handshake_hash())
        })?;
        Ok(DetailsAnswer {
            auth,
            details: permission::encode_hash(&details),
        })
    }
}

/// Decodes a `0x01` output plaintext.
#[uniffi::export]
pub fn decode_term_output(plaintext: Vec<u8>) -> FfiResult<TermOutput> {
    let frame = Output::decode(&plaintext)?;
    Ok(TermOutput {
        stream: frame.stream,
        off: frame.off,
        flags: frame.flags,
        bytes: frame.bytes,
    })
}

/// Encodes a `0x02` typed-keys plaintext (1 to 4096 bytes).
#[uniffi::export]
pub fn encode_term_input(stream: u32, seq: u32, bytes: Vec<u8>) -> FfiResult<Vec<u8>> {
    Ok(Input { stream, seq, bytes }.encode()?)
}
