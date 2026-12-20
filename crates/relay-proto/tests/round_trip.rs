//! In-memory pairing and paired sessions through encoded data frames.

use terminator_relay_proto::app::{
    DaemonEvent, DaemonMessage, NoticeItem, PhoneOp, PhoneRequest, Response,
};
use terminator_relay_proto::control::{DeviceEntry, DeviceList};
use terminator_relay_proto::frame::DataFrame;
use terminator_relay_proto::keys::{self, b64};
use terminator_relay_proto::pairing::{PairingSecret, PairingUrl};
use terminator_relay_proto::session::{
    DaemonHandshake, DeviceBind, Expect, PairingProof, PhoneHandshake, Transport,
};
use terminator_relay_proto::{Error, LocalSigner, Result};

/// Sends bytes through an encoded data frame, as the relay would forward them.
fn wire(body: Vec<u8>) -> Result<Vec<u8>> {
    let encoded = DataFrame::data([7; 16], body).encode()?;
    Ok(DataFrame::decode(&encoded)?.body)
}

struct Sides<'a> {
    daemon: &'a LocalSigner,
    device: &'a LocalSigner,
    fingerprint: [u8; 32],
}

struct Session {
    phone: Transport,
    daemon: Transport,
    bind: DeviceBind,
    phone_sas: String,
    daemon_sas: String,
}

fn connect(
    sides: &Sides<'_>,
    expect: Expect<'_>,
    proof: Option<PairingProof<'_>>,
) -> Result<Session> {
    let room = keys::room_id(&sides.daemon.public_key_bytes())?;
    let (mut phone, msg1) = PhoneHandshake::start(&room)?;
    let (daemon, msg2) = DaemonHandshake::respond(&room, &wire(msg1)?, sides.daemon)?;
    let daemon_pub = phone.read_message2(&wire(msg2)?, &sides.fingerprint)?;
    assert_eq!(daemon_pub, sides.daemon.public_key_bytes());
    assert_eq!(phone.handshake_hash(), Some(daemon.handshake_hash()));
    let phone_sas = phone.sas()?;
    let daemon_sas = daemon.sas();
    let (phone_transport, msg3) = phone.finish(sides.device, proof)?;
    let (daemon_transport, bind) = daemon.read_device_bind(&wire(msg3)?, expect)?;
    Ok(Session {
        phone: phone_transport,
        daemon: daemon_transport,
        bind,
        phone_sas,
        daemon_sas,
    })
}

#[test]
fn pairing_then_paired_session_exchanges_app_messages() {
    let daemon = LocalSigner::generate();
    let device = LocalSigner::generate();
    let room = keys::room_id(&daemon.public_key_bytes()).unwrap();
    let secret = PairingSecret::generate();
    let qr = PairingUrl {
        relay: "https://relay.example.com/base?x=1&y=2".into(),
        room_id: room.clone(),
        secret: secret.clone(),
        fingerprint: keys::fingerprint(&daemon.public_key_bytes()),
    };
    let scanned = PairingUrl::parse(&qr.to_url()).unwrap();
    assert_eq!(scanned, qr);

    let sides = Sides {
        daemon: &daemon,
        device: &device,
        fingerprint: scanned.fingerprint,
    };
    let proof = PairingProof {
        secret: &scanned.secret,
        device_name: "Ohad\n iPhone",
    };
    let mut paired = connect(&sides, Expect::Pairing(&secret), Some(proof)).unwrap();
    assert_eq!(paired.phone_sas, paired.daemon_sas);
    assert_eq!(paired.phone_sas.len(), 6);
    assert_eq!(paired.bind.name.as_deref(), Some("Ohad iPhone"));
    assert_eq!(paired.bind.public_key, device.public_key_bytes());

    let push_key = keys::random_bytes::<32>();
    let event = DaemonMessage::Event(DaemonEvent::Paired {
        push_key: b64(&push_key),
    });
    let sealed = paired.daemon.encrypt(&event.encode().unwrap()).unwrap();
    let opened = paired.phone.decrypt(&wire(sealed).unwrap()).unwrap();
    assert_eq!(DaemonMessage::decode(&opened).unwrap(), event);

    // Later: a paired session checks the signed device list.
    let list = DeviceList {
        version: 2,
        devices: vec![DeviceEntry::new(&device.public_key_bytes(), "iPhone").unwrap()],
    };
    let mut session = connect(&sides, Expect::Paired(&list), None).unwrap();
    assert_eq!(session.bind.name, None);
    assert_ne!(
        session.phone.handshake_hash(),
        paired.phone.handshake_hash()
    );

    let request = PhoneRequest {
        id: 9,
        op: PhoneOp::Reply {
            notice: "n-1".into(),
            state: "waiting_input".into(),
            text: "yes\r\nplease\u{7}".into(),
        },
    };
    let sealed = session.phone.encrypt(&request.encode().unwrap()).unwrap();
    let received =
        PhoneRequest::decode(&session.daemon.decrypt(&wire(sealed).unwrap()).unwrap()).unwrap();
    let PhoneOp::Reply { text, .. } = &received.op else {
        panic!("not a reply: {received:?}");
    };
    assert_eq!(text, "yesplease");

    let mut response = Response::ok(9);
    response.items = Some(vec![NoticeItem {
        id: "n-1".into(),
        state: "waiting_input".into(),
        agent: "claude".into(),
        project: "terminator".into(),
        project_id: None,
        created_ms: 1,
        text: None,
        permission: None,
        session: None,
    }]);
    let reply = DaemonMessage::Response(response);
    let sealed = session.daemon.encrypt(&reply.encode().unwrap()).unwrap();
    let decoded =
        DaemonMessage::decode(&session.phone.decrypt(&wire(sealed).unwrap()).unwrap()).unwrap();
    assert_eq!(decoded, reply);

    let stale = DaemonMessage::Response(Response::error(10, "stale"));
    let json = String::from_utf8(stale.encode().unwrap()).unwrap();
    assert_eq!(json, r#"{"id":10,"ok":false,"error":"stale"}"#);
}

#[test]
fn wrong_daemon_key_for_fingerprint_is_refused() {
    let daemon = LocalSigner::generate();
    let other = LocalSigner::generate();
    let device = LocalSigner::generate();
    let sides = Sides {
        daemon: &daemon,
        device: &device,
        fingerprint: keys::fingerprint(&other.public_key_bytes()),
    };
    let secret = PairingSecret::generate();
    let result = connect(&sides, Expect::Pairing(&secret), None);
    assert_eq!(result.err(), Some(Error::WrongPeer));
}

#[test]
fn pairing_without_the_qr_secret_is_refused() {
    let daemon = LocalSigner::generate();
    let device = LocalSigner::generate();
    let sides = Sides {
        daemon: &daemon,
        device: &device,
        fingerprint: keys::fingerprint(&daemon.public_key_bytes()),
    };
    let secret = PairingSecret::generate();
    let guess = PairingSecret::generate();
    let proof = PairingProof {
        secret: &guess,
        device_name: "x",
    };
    assert_eq!(
        connect(&sides, Expect::Pairing(&secret), Some(proof)).err(),
        Some(Error::BadMac)
    );
    assert_eq!(
        connect(&sides, Expect::Pairing(&secret), None).err(),
        Some(Error::BadMac)
    );
}

#[test]
fn a_device_bind_with_the_daemon_key_is_refused() {
    // A pairing phone that echoes the daemon's own bind (same `bind`
    // context for both roles) must not become a device.
    let daemon = LocalSigner::generate();
    let sides = Sides {
        daemon: &daemon,
        device: &daemon,
        fingerprint: keys::fingerprint(&daemon.public_key_bytes()),
    };
    let secret = PairingSecret::generate();
    let proof = PairingProof {
        secret: &secret,
        device_name: "x",
    };
    assert_eq!(
        connect(&sides, Expect::Pairing(&secret), Some(proof)).err(),
        Some(Error::WrongPeer)
    );
}

#[test]
fn unlisted_device_is_refused() {
    let daemon = LocalSigner::generate();
    let device = LocalSigner::generate();
    let listed = LocalSigner::generate();
    let sides = Sides {
        daemon: &daemon,
        device: &device,
        fingerprint: keys::fingerprint(&daemon.public_key_bytes()),
    };
    let list = DeviceList {
        version: 1,
        devices: vec![DeviceEntry::new(&listed.public_key_bytes(), "other").unwrap()],
    };
    assert_eq!(
        connect(&sides, Expect::Paired(&list), None).err(),
        Some(Error::WrongPeer)
    );
}

#[test]
fn tampered_transport_message_fails_to_decrypt() {
    let daemon = LocalSigner::generate();
    let device = LocalSigner::generate();
    let sides = Sides {
        daemon: &daemon,
        device: &device,
        fingerprint: keys::fingerprint(&daemon.public_key_bytes()),
    };
    let secret = PairingSecret::generate();
    let proof = PairingProof {
        secret: &secret,
        device_name: "x",
    };
    let mut session = connect(&sides, Expect::Pairing(&secret), Some(proof)).unwrap();
    let mut sealed = session.phone.encrypt(b"{}").unwrap();
    if let Some(byte) = sealed.first_mut() {
        *byte ^= 1;
    }
    assert_eq!(session.daemon.decrypt(&sealed).err(), Some(Error::Decrypt));
}

#[test]
fn handshake_steps_out_of_order_are_refused() {
    let (mut phone, _msg1) = PhoneHandshake::start("AAAAAAAAAAAAAAAAAAAAAA").unwrap();
    assert!(matches!(phone.sas(), Err(Error::State(_))));
    let device = LocalSigner::generate();
    assert!(matches!(phone.finish(&device, None), Err(Error::State(_))));
}
