//! Formal, property-based checks of the relay protocol's security rules:
//! daemon-signed control frames verify only for the matching key, room and
//! frame kind; pairing links round-trip; pairing secrets bind their MAC to
//! room and handshake; and hello signatures bind the nonce.

use proptest::prelude::*;
use terminator_relay_proto::control::{
    ControlFrame, DeviceEntry, DeviceList, MAX_PAIRING_AHEAD_MS, PairingSlot, RoomKey, Verified,
    devices_frame, pairing_frame, pairing_hello, signed_hello, verify_frame, verify_hello,
};
use terminator_relay_proto::keys::{self, b64};
use terminator_relay_proto::pairing::{PairingSecret, PairingUrl, sas};
use terminator_relay_proto::{Error, LocalSigner};

fn signer() -> impl Strategy<Value = LocalSigner> {
    proptest::array::uniform32(any::<u8>()).prop_filter_map("valid P-256 scalar", |bytes| {
        LocalSigner::from_secret_bytes(&bytes).ok()
    })
}

fn room() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9_-]{1,40}"
}

fn verifies(frame: &ControlFrame, room_id: &str, public_key: &[u8], now: u64) -> bool {
    verify_frame(
        frame,
        RoomKey {
            room_id,
            daemon_pub: public_key,
        },
        now,
    )
    .is_ok()
}

fn flip_first(text: &str) -> Option<String> {
    let mut chars: Vec<char> = text.chars().collect();
    let first = *chars.first()?;
    let replacement = if first == 'A' { 'B' } else { 'A' };
    *chars.first_mut()? = replacement;
    Some(chars.into_iter().collect())
}

proptest! {
    #[test]
    fn signed_devices_frame_verifies_only_for_its_key_room_and_kind(
        signer in signer(),
        other in signer(),
        room_id in room(),
        version in any::<u64>(),
    ) {
        let list = DeviceList { version, devices: Vec::new() };
        let frame = devices_frame(&signer, &room_id, &list).unwrap();
        let now = 1_000_000_u64;
        let room_bytes = signer.public_key_bytes();

        let verified = verify_frame(
            &frame,
            RoomKey { room_id: &room_id, daemon_pub: &room_bytes },
            now,
        ).unwrap();
        prop_assert_eq!(verified, Verified::Devices(list.clone()));

        let other_room = format!("{room_id}x");
        prop_assert!(!verifies(&frame, &other_room, &room_bytes, now));
        let other_bytes = other.public_key_bytes();
        prop_assert!(!verifies(&frame, &room_id, &other_bytes, now));

        // The same signed bytes in another frame kind must not verify.
        if let ControlFrame::Devices { list, sig } = &frame {
            let cross = ControlFrame::Push { req: list.clone(), sig: sig.clone() };
            prop_assert!(!verifies(&cross, &room_id, &room_bytes, now));
            if let Some(bad) = flip_first(list) {
                let tampered = ControlFrame::Devices { list: bad, sig: sig.clone() };
                prop_assert!(!verifies(&tampered, &room_id, &room_bytes, now));
            }
            if let Some(bad) = flip_first(sig) {
                let tampered = ControlFrame::Devices { list: list.clone(), sig: bad };
                prop_assert!(!verifies(&tampered, &room_id, &room_bytes, now));
            }
        }
    }

    #[test]
    fn pairing_slot_expiry_and_token_binding(
        token in proptest::array::uniform32(any::<u8>()),
        other_token in proptest::array::uniform32(any::<u8>()),
        now in any::<u64>(),
        ahead in 0u64..=(MAX_PAIRING_AHEAD_MS.saturating_mul(2)),
    ) {
        let expires = now.saturating_add(ahead);
        let slot = PairingSlot::open(&token, expires);
        prop_assert_eq!(
            slot.validate(now).is_ok(),
            expires <= now.saturating_add(MAX_PAIRING_AHEAD_MS)
        );
        if slot.validate(now).is_ok() {
            prop_assert_eq!(slot.accepts(&token, now), now < expires);
            prop_assert!(!slot.accepts(&other_token, now));
            prop_assert!(!slot.accepts(&token, expires));
        }
        let partial = PairingSlot {
            version: None,
            token_hash: slot.token_hash.clone(),
            expires_ms: None,
        };
        prop_assert!(partial.validate(now).is_err());
    }

    #[test]
    fn signed_pairing_frame_binds_room_and_expiry(
        signer in signer(),
        room_id in room(),
        token in proptest::array::uniform32(any::<u8>()),
        now in any::<u64>(),
        ahead in 0u64..=MAX_PAIRING_AHEAD_MS,
    ) {
        let slot = PairingSlot::open(&token, now.saturating_add(ahead)).with_version(1);
        let frame = pairing_frame(&signer, &room_id, &slot, now).unwrap();
        let room_bytes = signer.public_key_bytes();
        prop_assert!(verifies(&frame, &room_id, &room_bytes, now));
        let other_room = format!("{room_id}x");
        prop_assert!(!verifies(&frame, &other_room, &room_bytes, now));
    }

    #[test]
    fn daemon_hello_binds_nonce_and_room_identity(
        signer in signer(),
        room_id in room(),
        nonce in proptest::collection::vec(any::<u8>(), 1..64),
        other_nonce in proptest::collection::vec(any::<u8>(), 1..64),
    ) {
        let room_id = keys::room_id(&signer.public_key_bytes()).unwrap_or(room_id);
        let challenge = b64(&nonce);
        let hello = signed_hello(&signer, &room_id, &challenge, true).unwrap();
        let ControlFrame::Hello(hello) = hello else {
            return Err(TestCaseError::fail("not a hello"));
        };
        prop_assert_eq!(
            verify_hello(&hello, &room_id, &nonce).unwrap(),
            signer.public_key_bytes()
        );
        if other_nonce != nonce {
            prop_assert!(verify_hello(&hello, &room_id, &other_nonce).is_err());
        }
        let wrong_room = format!("{room_id}x");
        prop_assert!(verify_hello(&hello, &wrong_room, &nonce).is_err());
    }

    #[test]
    fn pairing_link_round_trips_and_carries_the_secret(
        bytes in proptest::array::uniform16(any::<u8>()),
        secret_bytes in proptest::array::uniform32(any::<u8>()),
        fingerprint in proptest::array::uniform32(any::<u8>()),
    ) {
        let room_id = b64(&bytes);
        let secret = PairingSecret::from_bytes(secret_bytes);
        let url = PairingUrl {
            relay: "https://relay.example/base".into(),
            room_id,
            secret: secret.clone(),
            fingerprint,
        };
        let parsed = PairingUrl::parse(&url.to_url()).unwrap();
        prop_assert_eq!(&parsed, &url);
        let text = url.to_url();
        let foreign = text.replacen("terminator://", "https://", 1);
        prop_assert!(PairingUrl::parse(&foreign).is_err());
    }

    #[test]
    fn pairing_secret_mac_binds_room_handshake_and_key(
        secret_bytes in proptest::array::uniform32(any::<u8>()),
        other_bytes in proptest::array::uniform32(any::<u8>()),
        room_id in room(),
        handshake in proptest::collection::vec(any::<u8>(), 1..64),
    ) {
        let secret = PairingSecret::from_bytes(secret_bytes);
        let other = PairingSecret::from_bytes(other_bytes);
        let mac = secret.mac(&room_id, &handshake).unwrap();
        prop_assert!(secret.verify_mac(&room_id, &handshake, &mac).is_ok());
        prop_assert_eq!(secret.token().unwrap(), secret.token().unwrap());
        if secret_bytes != other_bytes {
            prop_assert!(other.verify_mac(&room_id, &handshake, &mac).is_err());
        }
        let other_room = format!("{room_id}x");
        prop_assert!(secret.verify_mac(&other_room, &handshake, &mac).is_err());
        let mut other_hash = handshake.clone();
        other_hash.push(0);
        prop_assert!(secret.verify_mac(&room_id, &other_hash, &mac).is_err());
        if let Some(bad) = flip_first(&b64(&mac)) {
            let bad = keys::unb64(&bad).unwrap();
            prop_assert!(secret.verify_mac(&room_id, &handshake, &bad).is_err());
        }
        let code = sas(&room_id, &handshake);
        prop_assert_eq!(code.len(), 6);
        prop_assert!(code.bytes().all(|b| b.is_ascii_digit()));
        prop_assert_eq!(code, sas(&room_id, &handshake));
    }

    #[test]
    fn context_encoding_separates_label_room_and_bytes(
        label in "[a-z]{1,8}",
        room_id in "[a-z]{1,8}",
        bytes in proptest::collection::vec(any::<u8>(), 0..16),
    ) {
        let base = keys::ctx(&label, &room_id, &bytes);
        prop_assert_ne!(&base, &keys::ctx(&format!("{label}x"), &room_id, &bytes));
        prop_assert_ne!(&base, &keys::ctx(&label, &format!("{room_id}x"), &bytes));
        let mut more = bytes.clone();
        more.push(1);
        prop_assert_ne!(&base, &keys::ctx(&label, &room_id, &more));
    }

    #[test]
    fn device_list_validation_rejects_mismatched_ids_and_dirty_names(
        signer in signer(),
        version in any::<u64>(),
    ) {
        let key = signer.public_key_bytes();
        let entry = DeviceEntry::new(&key, "iPhone\n\t").unwrap();
        prop_assert_eq!(&entry.name, "iPhone");
        let list = DeviceList { version, devices: vec![entry.clone()] };
        prop_assert!(list.validate().is_ok());
        let mut wrong_id = list.clone();
        if let Some(device) = wrong_id.devices.first_mut() {
            device.id = "wrong".into();
        }
        prop_assert!(wrong_id.validate().is_err());
        let duplicate = DeviceList { version, devices: vec![entry.clone(), entry.clone()] };
        prop_assert!(duplicate.validate().is_err());
        let dirty = DeviceList {
            version,
            devices: vec![DeviceEntry {
                name: "bad\u{7}name".into(),
                ..entry
            }],
        };
        prop_assert!(dirty.validate().is_err());
    }

    #[test]
    fn pairing_hello_is_never_a_signed_hello(
        token in proptest::array::uniform32(any::<u8>()),
        nonce in proptest::collection::vec(any::<u8>(), 1..32),
    ) {
        let ControlFrame::Hello(hello) = pairing_hello(&token) else {
            return Err(TestCaseError::fail("not a hello"));
        };
        prop_assert!(matches!(verify_hello(&hello, "room", &nonce), Err(Error::BadFrame(_))));
    }

    #[test]
    fn device_hello_verifies_only_with_its_nonce(
        signer in signer(),
        room_id in room(),
        nonce in proptest::collection::vec(any::<u8>(), 1..32),
        other_nonce in proptest::collection::vec(any::<u8>(), 1..32),
    ) {
        let challenge = b64(&nonce);
        let frame = signed_hello(&signer, &room_id, &challenge, false).unwrap();
        let ControlFrame::Hello(hello) = frame else {
            return Err(TestCaseError::fail("not a hello"));
        };
        prop_assert_eq!(
            verify_hello(&hello, &room_id, &nonce).unwrap(),
            signer.public_key_bytes()
        );
        if other_nonce != nonce {
            prop_assert!(verify_hello(&hello, &room_id, &other_nonce).is_err());
        }
    }
}

#[test]
fn frame_json_round_trip_and_unknown_frames_are_refused() {
    let signer = LocalSigner::generate();
    let room_id = keys::room_id(&signer.public_key_bytes()).unwrap();
    let list = DeviceList::default();
    let frame = devices_frame(&signer, &room_id, &list).unwrap();
    let json = frame.to_json().unwrap();
    assert_eq!(ControlFrame::from_json(&json).unwrap(), frame);
    let hello = pairing_hello(&[9; 32]);
    let json = hello.to_json().unwrap();
    assert_eq!(ControlFrame::from_json(&json).unwrap(), hello);
    assert!(ControlFrame::from_json(r#"{"t":"unknown"}"#).is_err());
    let public_key = signer.public_key_bytes();
    let room = RoomKey {
        room_id: &room_id,
        daemon_pub: &public_key,
    };
    let rejected = verify_frame(&ControlFrame::Challenge { nonce: "x".into() }, room, 0);
    assert!(matches!(rejected, Err(Error::BadFrame(_))));
}
