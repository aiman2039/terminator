//! Control frames, data frames, push and app message checks.

use terminator_relay_proto::app::{PhoneOp, PhoneRequest, clean_reply};
use terminator_relay_proto::control::{
    self, ControlFrame, DeviceEntry, DeviceList, Hello, PairingSlot, PushRequest, RoomKey, Verified,
};
use terminator_relay_proto::frame::{DataFrame, FrameKind, MAX_BODY, MAX_FRAME};
use terminator_relay_proto::keys::{self, b64};
use terminator_relay_proto::pairing::PairingSecret;
use terminator_relay_proto::push::{self, PushAlert, PushTarget, ReplayWindow};
use terminator_relay_proto::session::BindPayload;
use terminator_relay_proto::{Error, LocalSigner};

const NOW: u64 = 1_800_000_000_000;

fn room_of(signer: &LocalSigner) -> String {
    keys::room_id(&signer.public_key_bytes()).unwrap_or_default()
}

#[test]
fn signed_device_list_verifies_and_rejects_tampering() {
    let daemon = LocalSigner::generate();
    let device = LocalSigner::generate();
    let room = room_of(&daemon);
    let list = DeviceList {
        version: 3,
        devices: vec![DeviceEntry::new(&device.public_key_bytes(), "iPhone").unwrap()],
    };
    let frame = control::devices_frame(&daemon, &room, &list).unwrap();
    let parsed = ControlFrame::from_json(&frame.to_json().unwrap()).unwrap();
    let key = RoomKey {
        room_id: &room,
        daemon_pub: &daemon.public_key_bytes(),
    };
    assert_eq!(
        control::verify_frame(&parsed, key, NOW).unwrap(),
        Verified::Devices(list.clone())
    );

    let other = LocalSigner::generate();
    let wrong_key = RoomKey {
        room_id: &room,
        daemon_pub: &other.public_key_bytes(),
    };
    assert_eq!(
        control::verify_frame(&parsed, wrong_key, NOW),
        Err(Error::BadSignature)
    );

    let ControlFrame::Devices { sig, .. } = &parsed else {
        panic!("not a devices frame");
    };
    let mut forged = list;
    forged.version = 4;
    let forged = ControlFrame::Devices {
        list: b64(&serde_json::to_vec(&forged).unwrap()),
        sig: sig.clone(),
    };
    assert_eq!(
        control::verify_frame(&forged, key, NOW),
        Err(Error::BadSignature)
    );

    // A signature for another room does not carry over.
    let other_room = RoomKey {
        room_id: "AAAAAAAAAAAAAAAAAAAAAA",
        daemon_pub: &daemon.public_key_bytes(),
    };
    assert_eq!(
        control::verify_frame(&parsed, other_room, NOW),
        Err(Error::BadSignature)
    );
}

#[test]
fn pairing_slot_is_bounded_and_single_token() {
    let daemon = LocalSigner::generate();
    let room = room_of(&daemon);
    let secret = PairingSecret::generate();
    let token = secret.token().unwrap();
    let slot = PairingSlot::open(&token, NOW + control::MAX_PAIRING_AHEAD_MS);
    assert!(control::pairing_frame(&daemon, &room, &slot, NOW).is_ok());
    let too_long = PairingSlot::open(&token, NOW + control::MAX_PAIRING_AHEAD_MS + 1);
    assert!(matches!(
        control::pairing_frame(&daemon, &room, &too_long, NOW),
        Err(Error::Invalid(_))
    ));
    assert!(slot.accepts(&token, NOW));
    assert!(!slot.accepts(&[0; 32], NOW));
    assert!(!slot.accepts(&token, NOW + control::MAX_PAIRING_AHEAD_MS));
    assert!(!PairingSlot::closed().accepts(&token, NOW));
    let closed = control::pairing_frame(&daemon, &room, &PairingSlot::closed(), NOW).unwrap();
    let ControlFrame::Pairing { slot, .. } = &closed else {
        panic!("not a pairing frame");
    };
    assert_eq!(keys::unb64(slot).unwrap(), b"{}");
}

#[test]
fn hello_signatures_bind_room_and_nonce() {
    let daemon = LocalSigner::generate();
    let room = room_of(&daemon);
    let nonce = keys::random_bytes::<32>();
    let ControlFrame::Hello(hello) =
        control::signed_hello(&daemon, &room, &b64(&nonce), true).unwrap()
    else {
        panic!("not a hello");
    };
    assert_eq!(
        control::verify_hello(&hello, &room, &nonce).unwrap(),
        daemon.public_key_bytes()
    );
    assert_eq!(
        control::verify_hello(&hello, &room, &[0; 32]),
        Err(Error::BadSignature)
    );
    // A daemon cannot claim a room that is not the hash of its key.
    let squatter = LocalSigner::generate();
    let ControlFrame::Hello(squat) =
        control::signed_hello(&squatter, &room, &b64(&nonce), true).unwrap()
    else {
        panic!("not a hello");
    };
    assert_eq!(
        control::verify_hello(&squat, &room, &nonce),
        Err(Error::WrongPeer)
    );
    // Device hellos need not match the room hash, only the signature.
    let device = LocalSigner::generate();
    let ControlFrame::Hello(device_hello) =
        control::signed_hello(&device, &room, &b64(&nonce), false).unwrap()
    else {
        panic!("not a hello");
    };
    assert!(matches!(device_hello, Hello::Device { .. }));
    assert!(control::verify_hello(&device_hello, &room, &nonce).is_ok());
}

#[test]
fn bind_with_bad_signature_is_refused() {
    let signer = LocalSigner::generate();
    let h = [9u8; 32];
    let mut bind = BindPayload::sign(&signer, "room", &h).unwrap();
    assert!(bind.verify("room", &h).is_ok());
    assert_eq!(bind.verify("room", &[8; 32]), Err(Error::BadSignature));
    bind.sig = b64(&[1; 64]);
    assert_eq!(bind.verify("room", &h), Err(Error::BadSignature));
}

#[test]
fn push_round_trip_and_replay() {
    let key = [5u8; 32];
    let target = PushTarget {
        key: &key,
        room_id: "room",
        device_id: "device",
    };
    let alert = PushAlert {
        title: "Agent waiting".into(),
        body: Some("Proceed?".into()),
        notice: Some("n-2".into()),
        ..PushAlert::default()
    };
    let mut window = ReplayWindow::default();
    let first = push::seal(target, 5, &alert).unwrap();
    let second = push::seal(target, 3, &alert).unwrap();
    assert_eq!(
        push::open_checked(target, &first, &mut window).unwrap(),
        (5, alert.clone())
    );
    assert_eq!(
        push::open_checked(target, &second, &mut window).unwrap().0,
        3
    );
    assert_eq!(
        push::open_checked(target, &first, &mut window),
        Err(Error::Replay)
    );
    assert_eq!(
        push::open_checked(target, &second, &mut window),
        Err(Error::Replay)
    );

    let far = push::seal(target, 500, &alert).unwrap();
    assert!(push::open_checked(target, &far, &mut window).is_ok());
    let old = push::seal(target, 400, &alert).unwrap();
    assert_eq!(
        push::open_checked(target, &old, &mut window),
        Err(Error::Replay)
    );

    let other_device = PushTarget {
        device_id: "other",
        ..target
    };
    assert_eq!(push::open(other_device, &first), Err(Error::Decrypt));
    assert!(push::seal(target, 0, &alert).is_err());
}

#[test]
fn push_request_limits_payload_size() {
    let daemon = LocalSigner::generate();
    let room = room_of(&daemon);
    let req = PushRequest {
        device: b64(&[1; 16]),
        apns_token: "ab".repeat(32),
        payload: "A".repeat(control::MAX_PUSH_PAYLOAD + 1),
        seq: 1,
        collapse: None,
    };
    assert_eq!(
        control::push_frame(&daemon, &room, &req),
        Err(Error::TooLarge)
    );
    let bad_token = PushRequest {
        apns_token: "xyz".into(),
        payload: b64(b"ok"),
        ..req
    };
    assert!(matches!(
        control::push_frame(&daemon, &room, &bad_token),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn data_frames_round_trip_and_cap_size() {
    let frame = DataFrame::data([3; 16], vec![1, 2, 3]);
    assert_eq!(DataFrame::decode(&frame.encode().unwrap()).unwrap(), frame);
    assert!(DataFrame::data([0; 16], vec![0; MAX_BODY]).encode().is_ok());
    assert_eq!(
        DataFrame::data([0; 16], vec![0; MAX_BODY + 1]).encode(),
        Err(Error::TooLarge)
    );
    assert_eq!(
        DataFrame::decode(&vec![1; MAX_FRAME + 1]),
        Err(Error::TooLarge)
    );
    assert!(matches!(
        DataFrame::decode(&[1; 5]),
        Err(Error::BadFrame(_))
    ));
    assert!(matches!(
        DataFrame::decode(&[9; 17]),
        Err(Error::BadFrame(_))
    ));
    let mut online = vec![FrameKind::PeerState.byte()];
    online.extend([0; 16]);
    online.push(1);
    assert_eq!(
        DataFrame::decode(&online).unwrap().peer_online(),
        Some(true)
    );
}

#[test]
fn app_requests_are_validated() {
    assert_eq!(clean_reply("ok\n\tgo\u{1b}[A").unwrap(), "okgo[A");
    assert_eq!(
        clean_reply("ok\u{202e}go\u{2066}\u{200f}\u{2028}").unwrap(),
        "okgo"
    );
    assert!(clean_reply("\n\r\u{202e}").is_err());
    assert_eq!(clean_reply(&"x".repeat(2049)), Err(Error::TooLarge));
    let json = br#"{"id":1,"op":"snooze","notice":"n","minutes":15}"#;
    assert_eq!(
        PhoneRequest::decode(json).unwrap().op,
        PhoneOp::Snooze {
            notice: "n".into(),
            minutes: 15
        }
    );
    assert!(PhoneRequest::decode(br#"{"id":1,"op":"spawn","cmd":"sh"}"#).is_err());
    assert!(PhoneRequest::decode(br#"{"id":1,"op":"snooze","notice":"n","minutes":0}"#).is_err());
    assert!(PhoneRequest::decode(br#"{"id":1,"op":"apns","token":"zz"}"#).is_err());
    assert!(PhoneRequest::decode(br#"{"id":1,"op":"peek","notice":""}"#).is_err());
    let list = PhoneRequest {
        id: 2,
        op: PhoneOp::List,
    }
    .encode()
    .unwrap();
    assert_eq!(list, br#"{"id":2,"op":"list"}"#);
    let ping = PhoneRequest {
        id: 3,
        op: PhoneOp::Ping,
    }
    .encode()
    .unwrap();
    assert_eq!(ping, br#"{"id":3,"op":"ping"}"#);
    assert_eq!(
        PhoneRequest::decode(br#"{"id":3,"op":"ping"}"#).unwrap().op,
        PhoneOp::Ping
    );
}

#[test]
fn daemon_messages_have_the_app_shapes() {
    use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, Response};
    let rejected = DaemonMessage::Event(DaemonEvent::PairingRejected);
    assert_eq!(rejected.encode().unwrap(), br#"{"op":"pairing_rejected"}"#);
    let paired = DaemonMessage::Event(DaemonEvent::Paired {
        push_key: b64(&[1; 32]),
    });
    assert_eq!(
        DaemonMessage::decode(&paired.encode().unwrap()).unwrap(),
        paired
    );
    let mut peek = Response::ok(4);
    peek.screen = Some("$ ls".into());
    assert_eq!(
        DaemonMessage::Response(peek).encode().unwrap(),
        br#"{"id":4,"ok":true,"screen":"$ ls"}"#
    );
    let stop = br#"{"id":5,"op":"apns","token":""}"#;
    assert!(PhoneRequest::decode(stop).is_ok());
}

#[test]
fn allow_and_deny_carry_the_notice_and_event_seq() {
    use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, NoticeItem, Permission};
    let allow = PhoneRequest {
        id: 3,
        op: PhoneOp::Allow {
            notice: "n".into(),
            event_seq: 7,
            auth: "c2ln".into(),
            details: String::new(),
        },
    };
    assert_eq!(
        allow.encode().unwrap(),
        br#"{"id":3,"op":"allow","notice":"n","event_seq":7,"auth":"c2ln"}"#,
        "an older daemon gets the same bytes as before"
    );
    let hash = "A".repeat(43);
    for (details, valid) in [(hash.as_str(), true), ("AAAA", false), ("*", false)] {
        let json = format!(
            r#"{{"id":3,"op":"allow","notice":"n","event_seq":7,"auth":"c2ln","details":"{details}"}}"#
        );
        assert_eq!(PhoneRequest::decode(json.as_bytes()).is_ok(), valid);
    }
    let ask = br#"{"id":5,"op":"permission_details","notice":"n","event_seq":7}"#;
    assert_eq!(PhoneRequest::decode(ask).unwrap().encode().unwrap(), ask);
    let deny = br#"{"id":4,"op":"deny","notice":"n","event_seq":7,"auth":"c2ln"}"#;
    assert_eq!(
        PhoneRequest::decode(deny).unwrap().op,
        PhoneOp::Deny {
            notice: "n".into(),
            event_seq: 7,
            auth: "c2ln".into(),
        }
    );
    assert!(PhoneRequest::decode(br#"{"id":1,"op":"allow","notice":""}"#).is_err());
    assert!(PhoneRequest::decode(br#"{"id":1,"op":"allow","notice":"n"}"#).is_err());
    assert!(
        PhoneRequest::decode(br#"{"id":1,"op":"allow","notice":"n","event_seq":7}"#).is_err(),
        "unsigned allow is not accepted"
    );
    let item = NoticeItem {
        id: "n".into(),
        agent: "claude".into(),
        project: "p".into(),
        project_id: None,
        state: "waiting_permission".into(),
        created_ms: 0,
        text: None,
        permission: Some(Permission {
            tool: "Bash".into(),
            summary: "ls".into(),
            event_seq: 7,
            truncated: true,
            details: false,
        }),
        session: None,
    };
    let event = DaemonMessage::Event(DaemonEvent::Notices {
        items: vec![item],
        capabilities: vec!["permission-reply-v2".into()],
    });
    let json: serde_json::Value = serde_json::from_slice(&event.encode().unwrap()).unwrap();
    assert_eq!(
        json["items"][0]["permission"],
        serde_json::json!({"tool":"Bash","summary":"ls","event_seq":7,"truncated":true})
    );
    assert_eq!(json["capabilities"][0], "permission-reply-v2");
    assert_eq!(
        DaemonMessage::decode(&event.encode().unwrap()).unwrap(),
        event
    );
}

#[test]
fn device_names_and_push_seq_validation_strip_bidi_and_reject_zero() {
    use terminator_relay_proto::control::clean_device_name;
    assert_eq!(clean_device_name("My\u{202e}iPhone\u{2066}"), "MyiPhone");
    let device = LocalSigner::generate();
    let entry = DeviceEntry::new(&device.public_key_bytes(), "A\u{202a}B").unwrap();
    assert_eq!(entry.name, "AB");
    assert!(
        DeviceList {
            version: 1,
            devices: vec![entry]
        }
        .validate()
        .is_ok()
    );

    let req = PushRequest {
        device: b64(&[1; 16]),
        apns_token: "ab".repeat(16),
        payload: b64(&[1, 2, 3]),
        seq: 0,
        collapse: None,
    };
    assert!(req.validate().is_err());
    let mut nonzero = req;
    nonzero.seq = 1;
    assert!(nonzero.validate().is_ok());
    let collapse = push::collapse_id(&[7; 32], "board:b/task:t").unwrap();
    assert_eq!(collapse.len(), 22);
    assert_ne!(
        collapse,
        push::collapse_id(&[8; 32], "board:b/task:t").unwrap()
    );
    assert_ne!(collapse, push::collapse_id(&[7; 32], "board:b").unwrap());
    nonzero.collapse = Some(collapse);
    assert!(nonzero.validate().is_ok());
    for bad in ["", "a b", "a+b", &"a".repeat(65)] {
        nonzero.collapse = Some(bad.to_owned());
        assert!(nonzero.validate().is_err(), "{bad:?}");
    }
    let slot = PairingSlot::closed().with_version(4);
    assert_eq!(
        serde_json::to_value(&slot).unwrap(),
        serde_json::json!({"version":4})
    );
}

#[test]
fn push_alert_new_fields_are_optional_both_ways() {
    let old: PushAlert = serde_json::from_str(r#"{"title":"t","notice":"n"}"#).unwrap();
    assert_eq!(old.notice.as_deref(), Some("n"));
    assert_eq!((old.kind, old.badge), (None, None));
    let swarm = PushAlert {
        title: "Swarm · b".into(),
        kind: Some(push::kind::WORKER_BLOCKED.into()),
        thread: Some("board:b/task:t".into()),
        board: Some("b".into()),
        task: Some("t".into()),
        badge: Some(2),
        ..PushAlert::default()
    };
    let json = serde_json::to_string(&swarm).unwrap();
    assert!(!json.contains("notice") && !json.contains("body") && !json.contains("session"));
    assert_eq!(serde_json::from_str::<PushAlert>(&json).unwrap(), swarm);
}
