use super::binary::{self, Input, Kind, Output, flags};
use super::*;
use crate::LocalSigner;
use crate::app::{PermissionAuth, PhoneRequest, Response};
use crate::session::MAX_PLAINTEXT;

const ROOM: &str = "AAAAAAAAAAAAAAAAAAAAAA";

fn auth(session: &str, mode: Mode, open_ctr: u64) -> OpenAuth<'_> {
    OpenAuth {
        kind: "term",
        session,
        mode,
        open_ctr,
    }
}

#[test]
fn open_auth_verifies_only_for_the_same_key_session_hash_mode_and_counter() {
    let phone = LocalSigner::generate();
    let other = LocalSigner::generate();
    let h = [7u8; 32];
    let signed = auth("s1", Mode::Control, 3);
    let sig = signed.sign(&phone, ROOM, &h).unwrap();
    let key = phone.public_key_bytes();
    assert!(signed.verify(&key, (ROOM, &h), &sig).is_ok());
    assert!(signed.verify(&key, (ROOM, &[8u8; 32]), &sig).is_err(), "h");
    assert!(
        signed
            .verify(&other.public_key_bytes(), (ROOM, &h), &sig)
            .is_err(),
        "key"
    );
    for changed in [
        auth("s2", Mode::Control, 3),
        auth("s1", Mode::View, 3),
        auth("s1", Mode::Control, 4),
    ] {
        assert!(changed.verify(&key, (ROOM, &h), &sig).is_err());
    }
    let chat = OpenAuth {
        kind: "chat",
        ..signed
    };
    assert!(chat.verify(&key, (ROOM, &h), &sig).is_err(), "kind");
}

#[test]
fn permission_auth_verifies_only_for_the_same_key_session_hash_notice_event_and_choice() {
    let phone = LocalSigner::generate();
    let other = LocalSigner::generate();
    let h = [9u8; 32];
    let auth = PermissionAuth {
        notice: "n1",
        event_seq: 7,
        allow: true,
    };
    let sig = auth.sign(&phone, ROOM, &h).unwrap();
    let key = phone.public_key_bytes();
    assert!(auth.verify(&key, (ROOM, &h), &sig).is_ok());
    assert!(auth.verify(&key, (ROOM, &[8u8; 32]), &sig).is_err(), "h");
    assert!(
        auth.verify(&other.public_key_bytes(), (ROOM, &h), &sig)
            .is_err(),
        "key"
    );
    for changed in [
        PermissionAuth {
            notice: "n2",
            event_seq: 7,
            allow: true,
        },
        PermissionAuth {
            notice: "n1",
            event_seq: 8,
            allow: true,
        },
        PermissionAuth {
            notice: "n1",
            event_seq: 7,
            allow: false,
        },
    ] {
        assert!(changed.verify(&key, (ROOM, &h), &sig).is_err());
    }
}

#[test]
fn largest_output_frame_fits_one_transport_message() {
    let frame = Output {
        stream: u32::MAX,
        off: u64::MAX,
        flags: flags::SNAPSHOT_START | flags::RESYNC,
        bytes: vec![b'x'; MAX_OUTPUT_CHUNK],
    }
    .encode()
    .unwrap();
    assert!(frame.len() <= MAX_PLAINTEXT);
    assert_eq!(binary::kind(&frame), Kind::Output);
    let back = Output::decode(&frame).unwrap();
    assert_eq!(
        (back.stream, back.off, back.bytes.len()),
        (u32::MAX, u64::MAX, MAX_OUTPUT_CHUNK)
    );
    let too_big = Output {
        stream: 1,
        off: 0,
        flags: 0,
        bytes: vec![0; MAX_OUTPUT_CHUNK + 1],
    };
    assert!(too_big.encode().is_err());
}

#[test]
fn json_and_binary_messages_are_told_apart_by_the_first_byte() {
    let input = Input {
        stream: 2,
        seq: 9,
        bytes: b"ls\r".to_vec(),
    }
    .encode()
    .unwrap();
    assert_eq!(binary::kind(&input), Kind::Input);
    assert_eq!(Input::decode(&input).unwrap().bytes, b"ls\r");
    assert_eq!(binary::kind(b"{\"id\":1}"), Kind::Json);
    assert_eq!(binary::kind(b"\x07"), Kind::Unknown);
    assert!(
        Input::decode(&[binary::INPUT, 0, 0, 0, 1, 0, 0, 0, 1]).is_err(),
        "empty"
    );
    let big = Input {
        stream: 1,
        seq: 1,
        bytes: vec![b'a'; MAX_INPUT + 1],
    };
    assert!(big.encode().is_err());
    assert!(Input::decode(&input[..5]).is_err());
}

#[test]
fn paste_strips_the_end_marker_and_escapes_and_never_adds_enter() {
    let clean = clean_paste("a\x1b[201~b\x1b[31mc\n").unwrap();
    assert_eq!(clean, "ab[31mc\n");
    assert!(!clean.contains('\x1b'));
    assert_eq!(clean_paste("one").unwrap(), "one");
    assert!(clean_paste("\x1b").is_err());
    assert!(clean_paste(&"x".repeat(MAX_PASTE + 1)).is_err());
    assert!(multi_line("a\nb"));
    assert!(!multi_line("a\n"));
    assert_eq!(clean_chat("hi\r\nthere").unwrap(), "hi\nthere");
    assert!(clean_chat(" \n ").is_err());
}

#[test]
fn terminal_requests_are_validated_on_decode() {
    let ok = br#"{"id":1,"op":"term_open","session":"s1","mode":"view","auth":"sig","open_ctr":1}"#;
    let request = PhoneRequest::decode(ok).unwrap();
    assert!(matches!(request.op, PhoneOp::TermOpen { take: false, .. }));
    for bad in [
        r#"{"id":1,"op":"term_open","session":"","mode":"view","auth":"x","open_ctr":1}"#,
        r#"{"id":1,"op":"term_open","session":"s","mode":"root","auth":"x","open_ctr":1}"#,
        r#"{"id":1,"op":"term_resize","stream":1,"rows":0,"cols":80}"#,
        r#"{"id":1,"op":"term_paste","stream":1,"text":"\u001b"}"#,
        r#"{"id":1,"op":"chat_send","chat":1,"text":" ","state":"waiting_input"}"#,
        r#"{"id":1,"op":"term_create","project":""}"#,
        r#"{"id":1,"op":"project_add","path":""}"#,
        r#"{"id":1,"op":"project_add","path":"/tmp/\u0000x"}"#,
    ] {
        assert!(PhoneRequest::decode(bad.as_bytes()).is_err(), "{bad}");
    }
    let added =
        PhoneRequest::decode(br#"{"id":3,"op":"project_add","path":"/tmp/new project"}"#).unwrap();
    assert!(matches!(added.op, PhoneOp::ProjectAdd { path } if path == "/tmp/new project"));
    let send = br#"{"id":2,"op":"chat_send","chat":1,"text":"go\r\n","state":"completed"}"#;
    let PhoneOp::ChatSend { text, submit, .. } = PhoneRequest::decode(send).unwrap().op else {
        panic!("chat_send");
    };
    assert_eq!((text.as_str(), submit), ("go\n", false));
}

#[test]
fn old_responses_still_decode_without_terminal_fields() {
    let response: Response = serde_json::from_str(r#"{"id":1,"ok":true}"#).unwrap();
    assert!(response.hosts.is_none() && response.opened.is_none());
    let json = serde_json::to_string(&Response::ok(1)).unwrap();
    assert_eq!(json, r#"{"id":1,"ok":true}"#);
}

#[test]
fn session_activity_and_done_today_round_trip_and_stay_optional() {
    let old = r#"{"projects":[],"sessions":[{"id":"s","project":"p","label":"zsh","kind":"shell","live":true,"rows":24,"cols":80}],"scope":"view"}"#;
    let info: HostsInfo = serde_json::from_str(old).unwrap();
    assert_eq!(info.done_today, None);
    assert_eq!(info.sessions[0].activity, None);
    assert_eq!(info.sessions[0].updated_at, None);
    let json = serde_json::to_string(&info).unwrap();
    assert!(!json.contains("activity") && !json.contains("updated_at"));
    assert!(!json.contains("done_today"));

    let mut info = info;
    info.done_today = Some(3);
    info.sessions[0].activity = Some("Running tests".into());
    info.sessions[0].updated_at = Some(1_750_000_000);
    let json = serde_json::to_string(&info).unwrap();
    assert!(json.contains(r#""done_today":3"#));
    assert!(json.contains(r#""activity":"Running tests""#));
    assert!(json.contains(r#""updated_at":1750000000"#));
    assert_eq!(serde_json::from_str::<HostsInfo>(&json).unwrap(), info);
}
