//! Fixed-key test vectors for the TypeScript relay (`testdata/vectors.json`).
//! ECDSA signatures are deterministic (RFC 6979), so the output is stable.

use crate::control::{self, DeviceEntry, DeviceList, PairingSlot, PushRequest};
use crate::keys::{self, b64, ctx};
use crate::pairing::{self, PairingSecret, PairingUrl};
use crate::permission::{self, DetailsAuth, Field};
use crate::push::{self, PushAlert};
use crate::session::BindPayload;
use crate::term::binary::{Input, Output};
use crate::term::{Mode, OpenAuth};
use crate::{LocalSigner, Result};
use serde::Serialize;

mod cases;

const DAEMON_SECRET: [u8; 32] = [0x11; 32];
const DEVICE_SECRET: [u8; 32] = [0x22; 32];
const NONCE: [u8; 32] = [0x33; 32];
const PAIRING_SECRET: [u8; 32] = [0x44; 32];
const HANDSHAKE_HASH: [u8; 32] = [0x55; 32];
const PUSH_KEY: [u8; 32] = [0x66; 32];
const NOW_MS: u64 = 1_800_000_000_000;
const TERM_OPEN: OpenAuth<'static> = OpenAuth {
    kind: "term",
    session: "s-1",
    mode: Mode::Control,
    open_ctr: 1,
};

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[derive(Serialize)]
struct Key {
    secret_hex: String,
    /// Compressed SEC1, base64url.
    #[serde(rename = "pub")]
    public_key: String,
    pub_uncompressed: String,
    jwk_x: String,
    jwk_y: String,
    id: String,
    fingerprint: String,
}

fn key(secret: [u8; 32]) -> Result<(LocalSigner, Key)> {
    let signer = LocalSigner::from_secret_bytes(&secret)?;
    let public_key = signer.public_key_bytes();
    let full = signer.public_key_uncompressed();
    Ok((
        signer,
        Key {
            secret_hex: hex(&secret),
            public_key: b64(&public_key),
            pub_uncompressed: b64(&full),
            jwk_x: b64(full.get(1..33).unwrap_or_default()),
            jwk_y: b64(full.get(33..65).unwrap_or_default()),
            id: keys::room_id(&public_key)?,
            fingerprint: b64(&keys::fingerprint(&public_key)),
        },
    ))
}

#[derive(Serialize)]
struct Vectors {
    note: &'static str,
    cases: cases::Cases,
    daemon: Key,
    device: Key,
    nonce: String,
    now_ms: u64,
    ctx_auth_hex: String,
    hello_daemon: String,
    hello_device: String,
    devices: String,
    pairing_secret: String,
    pairing_token: String,
    pairing_open: String,
    pairing_close: String,
    pairing_url: String,
    push_key: String,
    push_seq: u64,
    push_payload: String,
    push: String,
    handshake_hash: String,
    daemon_bind: String,
    sas: String,
    mac: String,
    #[serde(flatten)]
    term: TermVectors,
}

/// `remote-terminal-v1` and `permission-details-v1` vectors.
#[derive(Serialize)]
struct TermVectors {
    /// Open auth message (hex) and its device signature.
    term_open_hex: String,
    term_open_sig: String,
    /// An output frame: stream 3, off 10, flags 1, bytes "hi" (hex).
    term_output_hex: String,
    /// An input frame: stream 3, seq 2, bytes "ls\r" (hex).
    term_input_hex: String,
    /// `permission-details-v1`: tool "Edit" and these fields, notice "n-1",
    /// event 7.
    permission_fields: Vec<Field>,
    permission_details: String,
    permission_details_hex: String,
    permission_details_sig: String,
}

fn term_vectors(device: &LocalSigner, room: &str) -> Result<TermVectors> {
    let fields: Vec<Field> = [
        ("file_path", "/tmp/a.txt"),
        ("old_string", "one\n\ttwo"),
        ("new_string", "é"),
    ]
    .map(|(name, value)| Field {
        name: name.into(),
        value: value.into(),
    })
    .into();
    let details = permission::hash("Edit", &fields);
    let answer = DetailsAuth {
        notice: "n-1",
        event_seq: 7,
        details,
    };
    Ok(TermVectors {
        permission_fields: fields,
        permission_details: permission::encode_hash(&details),
        permission_details_hex: hex(&answer.message(room, &HANDSHAKE_HASH)),
        permission_details_sig: answer.sign(device, room, &HANDSHAKE_HASH)?,
        term_open_hex: hex(&TERM_OPEN.message(room, &HANDSHAKE_HASH)),
        term_open_sig: TERM_OPEN.sign(device, room, &HANDSHAKE_HASH)?,
        term_output_hex: hex(&Output {
            stream: 3,
            off: 10,
            flags: 1,
            bytes: b"hi".to_vec(),
        }
        .encode()?),
        term_input_hex: hex(&Input {
            stream: 3,
            seq: 2,
            bytes: b"ls\r".to_vec(),
        }
        .encode()?),
    })
}

/// The vectors as pretty JSON with a trailing newline.
pub fn generate() -> Result<String> {
    let (daemon, daemon_key) = key(DAEMON_SECRET)?;
    let (device, device_key) = key(DEVICE_SECRET)?;
    let room = daemon_key.id.clone();
    let nonce = b64(&NONCE);
    let secret = PairingSecret::from_bytes(PAIRING_SECRET);
    let token = secret.token()?;
    let list = DeviceList {
        version: 1,
        devices: vec![DeviceEntry::new(&device.public_key_bytes(), "Test iPhone")?],
    };
    let alert = PushAlert {
        title: "Agent waiting".into(),
        body: None,
        notice: Some("n-1".into()),
        ..PushAlert::default()
    };
    let target = push::PushTarget {
        key: &PUSH_KEY,
        room_id: &room,
        device_id: &device_key.id,
    };
    let push_payload = push::seal(target, 7, &alert)?;
    let req = PushRequest {
        device: device_key.id.clone(),
        apns_token: "ab".repeat(32),
        payload: push_payload.clone(),
        seq: 7,
        collapse: None,
    };
    let url = PairingUrl {
        relay: "https://relay.example.com".into(),
        room_id: room.clone(),
        secret: secret.clone(),
        fingerprint: keys::fingerprint(&daemon.public_key_bytes()),
    };
    let expires = NOW_MS.saturating_add(control::MAX_PAIRING_AHEAD_MS);
    let slot = PairingSlot::open(&token, expires);
    let signed = [
        ("auth", NONCE.to_vec()),
        ("devices", serde_json::to_vec(&list)?),
        ("pairing", serde_json::to_vec(&slot)?),
        ("push", serde_json::to_vec(&req)?),
        ("bind", HANDSHAKE_HASH.to_vec()),
    ];
    let vectors = Vectors {
        note: "Generated by terminator-relay-proto vectors::generate; do not edit.",
        cases: cases::build(&daemon, &device, &room, &signed)?,
        nonce: nonce.clone(),
        now_ms: NOW_MS,
        ctx_auth_hex: hex(&ctx("auth", &room, &NONCE)),
        hello_daemon: control::signed_hello(&daemon, &room, &nonce, true)?.to_json()?,
        hello_device: control::signed_hello(&device, &room, &nonce, false)?.to_json()?,
        devices: control::devices_frame(&daemon, &room, &list)?.to_json()?,
        pairing_secret: b64(&PAIRING_SECRET),
        pairing_token: b64(&token),
        pairing_open: control::pairing_frame(&daemon, &room, &slot, NOW_MS)?.to_json()?,
        pairing_close: control::pairing_frame(&daemon, &room, &PairingSlot::closed(), NOW_MS)?
            .to_json()?,
        pairing_url: url.to_url(),
        push_key: b64(&PUSH_KEY),
        push_seq: 7,
        push_payload,
        push: control::push_frame(&daemon, &room, &req)?.to_json()?,
        handshake_hash: b64(&HANDSHAKE_HASH),
        daemon_bind: serde_json::to_string(&BindPayload::sign(&daemon, &room, &HANDSHAKE_HASH)?)?,
        sas: pairing::sas(&room, &HANDSHAKE_HASH),
        mac: b64(&secret.mac(&room, &HANDSHAKE_HASH)?),
        term: term_vectors(&device, &room)?,
        daemon: daemon_key,
        device: device_key,
    };
    let mut text = serde_json::to_string_pretty(&vectors)?;
    text.push('\n');
    Ok(text)
}
