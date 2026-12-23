//! The UniFFI surface against the daemon side, with a Rust signer standing in
//! for the Secure Enclave.
#![cfg(feature = "uniffi")]

use terminator_relay_proto::ffi::{
    NoiseError, NoisePairing, NoiseSession, NoiseSigner, PermissionField, ShownPermission,
};
use terminator_relay_proto::keys;
use terminator_relay_proto::pairing::{self, PairingSecret};
use terminator_relay_proto::permission;
use terminator_relay_proto::session::{DaemonHandshake, Expect};
use terminator_relay_proto::{LocalSigner, Signer as _};

struct Enclave(LocalSigner);

impl NoiseSigner for Enclave {
    fn public_key(&self) -> Vec<u8> {
        self.0.public_key_bytes()
    }

    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, NoiseError> {
        self.0.sign(&message).map_err(|e| NoiseError::Signer {
            reason: e.to_string(),
        })
    }
}

#[test]
fn noise_session_pairs_and_exchanges_messages() {
    let daemon = LocalSigner::generate();
    let device = LocalSigner::generate();
    let room = keys::room_id(&daemon.public_key_bytes()).unwrap();
    let secret = PairingSecret::generate();
    let fp = keys::fingerprint(&daemon.public_key_bytes()).to_vec();
    let session = NoiseSession::new(room.clone(), fp);
    let msg1 = session.start().unwrap();
    let (responder, msg2) = DaemonHandshake::respond(&room, &msg1, &daemon).unwrap();
    let sas = responder.sas();
    let done = session
        .finish(
            msg2,
            Box::new(Enclave(device.clone())),
            Some(NoisePairing {
                secret: secret.as_bytes().to_vec(),
                device_name: "iPhone".into(),
            }),
        )
        .unwrap();
    assert_eq!(pairing::sas(&room, &done.handshake_hash), sas);
    let (mut transport, bind) = responder
        .read_device_bind(&done.message3, Expect::Pairing(&secret))
        .unwrap();
    assert_eq!(bind.public_key, device.public_key_bytes());
    let sealed = session.seal(br#"{"id":1,"op":"list"}"#.to_vec()).unwrap();
    assert_eq!(
        transport.decrypt(&sealed).unwrap(),
        br#"{"id":1,"op":"list"}"#
    );
    let back = transport.encrypt(b"{}").unwrap();
    assert_eq!(session.open(back).unwrap(), b"{}");
    signs_what_it_showed(&session, &device, (&room, &done.handshake_hash)).unwrap();
    assert!(matches!(session.start(), Err(NoiseError::State { .. })));
}

fn signs_what_it_showed(
    session: &NoiseSession,
    device: &LocalSigner,
    at: (&str, &[u8]),
) -> Result<(), NoiseError> {
    let shown = |value: &str| ShownPermission {
        notice: "n".into(),
        event_seq: 7,
        tool: "Write".into(),
        fields: vec![PermissionField {
            name: "content".into(),
            value: value.into(),
        }],
    };
    let signer = || Box::new(Enclave(device.clone()));
    let answer = session.sign_shown_permission(signer(), shown("a\nb"))?;
    let field = permission::Field {
        name: "content".into(),
        value: "a\nb".into(),
    };
    let details = permission::hash("Write", &[field]);
    assert_eq!(answer.details, permission::encode_hash(&details));
    let auth = permission::DetailsAuth {
        notice: "n",
        event_seq: 7,
        details,
    };
    let public_key = device.public_key_bytes();
    assert!(auth.verify(&public_key, at, &answer.auth).is_ok());
    assert!(
        session
            .sign_shown_permission(signer(), shown("a\u{202e}b"))
            .is_err(),
        "hidden text is never signed"
    );
    Ok(())
}

#[test]
fn noise_pairing_debug_output_redacts_the_secret() {
    let pairing = NoisePairing {
        secret: vec![0xAB; 32],
        device_name: "iPhone".into(),
    };
    let debug = format!("{pairing:?}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("171"), "{debug}");
}

#[test]
fn noise_session_refuses_a_daemon_that_is_not_pinned() {
    let daemon = LocalSigner::generate();
    let room = keys::room_id(&daemon.public_key_bytes()).unwrap();
    let session = NoiseSession::new(room.clone(), vec![0; 32]);
    let msg1 = session.start().unwrap();
    let (_, msg2) = DaemonHandshake::respond(&room, &msg1, &daemon).unwrap();
    let signer = Box::new(Enclave(LocalSigner::generate()));
    assert_eq!(
        session.finish(msg2, signer, None).err(),
        Some(NoiseError::WrongDaemon)
    );
    assert!(matches!(
        session.seal(vec![]),
        Err(NoiseError::State { .. })
    ));
}
