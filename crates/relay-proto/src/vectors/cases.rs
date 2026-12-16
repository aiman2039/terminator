//! Flat cases the Worker test reads (`relay/test/crypto.test.ts`):
//! `{pub, room_id}`, `{label, room_id, bytes, out}` and
//! `{pub, sig, label, room_id, bytes[, valid]}` / `{pub, sig, msg[, valid]}`.

use crate::keys::{self, b64, ctx};
use crate::{LocalSigner, Result, Signer as _};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct RoomCase {
    #[serde(rename = "pub")]
    public_key: String,
    room_id: String,
}

#[derive(Serialize)]
pub(super) struct CtxCase {
    label: &'static str,
    room_id: String,
    bytes: String,
    out: String,
}

#[derive(Serialize)]
pub(super) struct SigCase {
    #[serde(rename = "pub")]
    public_key: String,
    sig: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    room_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    msg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    valid: Option<bool>,
}

#[derive(Serialize)]
pub(super) struct Cases {
    room_ids: Vec<RoomCase>,
    ctx: Vec<CtxCase>,
    signatures: Vec<SigCase>,
}

/// One signed `ctx(label, room, bytes)` case.
fn sig_case(
    signer: &LocalSigner,
    label: &'static str,
    room: &str,
    bytes: &[u8],
) -> Result<SigCase> {
    Ok(SigCase {
        public_key: b64(&signer.public_key_bytes()),
        sig: b64(&signer.sign(&ctx(label, room, bytes))?),
        label: Some(label),
        room_id: Some(room.to_owned()),
        bytes: Some(b64(bytes)),
        msg: None,
        valid: None,
    })
}

/// Signed messages: `(label, bytes)` pairs as the daemon and device sign them.
pub(super) fn build(
    daemon: &LocalSigner,
    device: &LocalSigner,
    room: &str,
    signed: &[(&'static str, Vec<u8>)],
) -> Result<Cases> {
    let room_ids = [daemon, device]
        .iter()
        .map(|signer| {
            let public_key = signer.public_key_bytes();
            Ok(RoomCase {
                public_key: b64(&public_key),
                room_id: keys::room_id(&public_key)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut ctx_cases = vec![CtxCase {
        label: "noise",
        room_id: room.to_owned(),
        bytes: String::new(),
        out: b64(&ctx("noise", room, b"")),
    }];
    let mut signatures = Vec::new();
    for (label, bytes) in signed {
        ctx_cases.push(CtxCase {
            label,
            room_id: room.to_owned(),
            bytes: b64(bytes),
            out: b64(&ctx(label, room, bytes)),
        });
        signatures.push(sig_case(daemon, label, room, bytes)?);
    }
    let (_, auth) = signed.first().cloned().unwrap_or(("auth", Vec::new()));
    signatures.push(sig_case(device, "auth", room, &auth)?);
    // The same signature as a raw message.
    let msg = ctx("auth", room, &auth);
    signatures.push(SigCase {
        msg: Some(b64(&msg)),
        label: None,
        room_id: None,
        bytes: None,
        ..sig_case(daemon, "auth", room, &auth)?
    });
    // Tamper cases: flipped signature bit, other room, other key.
    let mut flipped = sig_case(daemon, "auth", room, &auth)?;
    let mut sig = keys::unb64(&flipped.sig)?;
    if let Some(byte) = sig.get_mut(5) {
        *byte ^= 1;
    }
    flipped.sig = b64(&sig);
    flipped.valid = Some(false);
    let mut other_room = sig_case(daemon, "auth", room, &auth)?;
    other_room.room_id = Some("AAAAAAAAAAAAAAAAAAAAAA".into());
    other_room.valid = Some(false);
    let mut other_key = sig_case(daemon, "auth", room, &auth)?;
    other_key.public_key = b64(&device.public_key_bytes());
    other_key.valid = Some(false);
    signatures.extend([flipped, other_room, other_key]);
    Ok(Cases {
        room_ids,
        ctx: ctx_cases,
        signatures,
    })
}
