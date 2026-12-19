//! `testdata/vectors.json` is what `vectors::generate` makes. To refresh it:
//! delete it (or set `RELAY_PROTO_WRITE_VECTORS=1`) and run `cargo test -p terminator-relay-proto --test vectors`.

use std::path::PathBuf;
use terminator_relay_proto::control::{self, ControlFrame, RoomKey, Verified};
use terminator_relay_proto::keys;
use terminator_relay_proto::vectors;

fn path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/vectors.json")
}

#[test]
fn vectors_are_stable_and_match_the_file() {
    let first = vectors::generate().unwrap();
    assert_eq!(first, vectors::generate().unwrap());
    if std::env::var_os("RELAY_PROTO_WRITE_VECTORS").is_some() || !path().exists() {
        std::fs::write(path(), &first).unwrap();
    }
    let saved = std::fs::read_to_string(path())
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        first, saved,
        "run with RELAY_PROTO_WRITE_VECTORS=1 to refresh"
    );
}

#[test]
fn saved_vectors_verify() {
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path()).unwrap()).unwrap();
    let text = |key: &str| saved[key].as_str().unwrap().to_owned();
    let daemon_pub = keys::unb64(saved["daemon"]["pub"].as_str().unwrap()).unwrap();
    let room = keys::room_id(&daemon_pub).unwrap();
    assert_eq!(room, saved["daemon"]["id"].as_str().unwrap());
    let key = RoomKey {
        room_id: &room,
        daemon_pub: &daemon_pub,
    };
    let now = saved["now_ms"].as_u64().unwrap();
    for name in ["devices", "pairing_open", "pairing_close", "push"] {
        let frame = ControlFrame::from_json(&text(name)).unwrap();
        assert!(control::verify_frame(&frame, key, now).is_ok(), "{name}");
    }
    let ControlFrame::Hello(hello) = ControlFrame::from_json(&text("hello_daemon")).unwrap() else {
        panic!("not a hello");
    };
    let nonce = keys::unb64(&text("nonce")).unwrap();
    assert_eq!(
        control::verify_hello(&hello, &room, &nonce).unwrap(),
        daemon_pub
    );
    let frame = ControlFrame::from_json(&text("pairing_open")).unwrap();
    let Verified::Pairing(slot) = control::verify_frame(&frame, key, now).unwrap() else {
        panic!("not a pairing slot");
    };
    assert!(slot.accepts(&keys::unb64(&text("pairing_token")).unwrap(), now));
}

#[test]
fn saved_cases_match_the_worker_rules() {
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path()).unwrap()).unwrap();
    let cases = &saved["cases"];
    let s = |v: &serde_json::Value, k: &str| v[k].as_str().map(str::to_owned);
    for case in cases["room_ids"].as_array().unwrap() {
        let public_key = keys::unb64(&s(case, "pub").unwrap()).unwrap();
        assert_eq!(keys::room_id(&public_key).ok(), s(case, "room_id"));
    }
    for case in cases["ctx"].as_array().unwrap() {
        let bytes = keys::unb64(&s(case, "bytes").unwrap()).unwrap();
        let out = keys::ctx(
            &s(case, "label").unwrap(),
            &s(case, "room_id").unwrap(),
            &bytes,
        );
        assert_eq!(Some(keys::b64(&out)), s(case, "out"));
    }
    let signatures = cases["signatures"].as_array().unwrap();
    assert!(signatures.iter().any(|c| c["valid"] == false));
    for case in signatures {
        let msg = match s(case, "msg") {
            Some(msg) => keys::unb64(&msg).unwrap(),
            None => keys::ctx(
                &s(case, "label").unwrap(),
                &s(case, "room_id").unwrap(),
                &keys::unb64(&s(case, "bytes").unwrap()).unwrap(),
            ),
        };
        let public_key = keys::unb64(&s(case, "pub").unwrap()).unwrap();
        let sig = keys::unb64(&s(case, "sig").unwrap()).unwrap();
        let valid = case["valid"].as_bool().unwrap_or(true);
        assert_eq!(
            keys::verify(&public_key, &msg, &sig).is_ok(),
            valid,
            "{case}"
        );
    }
}
