//! Full details of a permission prompt (`permission-details-v1`): an Allow
//! covers exactly the text the phone showed, and the text stays in memory.
use super::permission::Agent;
use super::pushes::open_push;
use super::terminal::{Msg, Rig, response, rig};
use crate::server::relock;
use std::time::{Duration, Instant};
use terminator_core::remote_relay::{PromptSignal, Scope, prompt};
use terminator_core::*;
use terminator_relay_proto::app::{Permission, PermissionAuth, PhoneOp, Response, error_code};
use terminator_relay_proto::permission::{self, Details, DetailsAuth, Field};

const MARKER: &str = "marker-in-the-edit";

/// The signal of a hook helper for an edit that inserts `bytes` of text.
fn edit(key: &str, bytes: usize) -> PromptSignal {
    let line = format!("{MARKER} \"quoted\"\n");
    let text: String = line.chars().cycle().take(bytes).collect();
    let input = serde_json::json!({
        "file_path": "/repo/src/main.rs",
        "old_string": "fn main() {}",
        "new_string": text,
    });
    PromptSignal::Open {
        key: key.into(),
        tool: "Edit".into(),
        summary: "/repo/src/main.rs".into(),
        truncated: Some(true),
        complete: false,
        details: prompt::tool_details("Edit", &input, None),
    }
}

fn hook(r: &Rig, id: &str, state: AgentState, signal: Option<PromptSignal>) {
    let mut event = Agent::new(&r.f, "claude").event(state, signal);
    event.event_id = id.into();
    r.f.shared.handle(Request::Hook(event)).unwrap();
}

/// A paired Notices-only phone and a run that waits on `signal`.
fn waiting(signal: PromptSignal) -> Rig {
    let r = rig(Scope::Notices, false);
    hook(&r, "e1", AgentState::Running, None);
    hook(&r, "e2", AgentState::WaitingPermission, Some(signal));
    r
}

fn offered(r: &mut Rig) -> (String, Permission) {
    let list = r.ask(PhoneOp::List);
    response(&list)
        .items
        .clone()
        .unwrap()
        .into_iter()
        .find_map(|item| Some((item.id, item.permission?)))
        .expect("an offered prompt")
}

fn fetch(r: &mut Rig, notice: &str, event_seq: u64) -> Response {
    let op = PhoneOp::PermissionDetails {
        notice: notice.into(),
        event_seq,
    };
    response(&r.ask(op)).clone()
}

fn details_auth(r: &Rig, notice: &str, event_seq: u64, details: [u8; 32]) -> String {
    let auth = DetailsAuth {
        notice,
        event_seq,
        details,
    };
    auth.sign(&r.key, r.relay.room(), r.phone.transport.handshake_hash())
        .unwrap()
}

fn plain_auth(r: &Rig, allow: bool, notice: &str, event_seq: u64) -> String {
    let auth = PermissionAuth {
        notice,
        event_seq,
        allow,
    };
    auth.sign(&r.key, r.relay.room(), r.phone.transport.handshake_hash())
        .unwrap()
}

/// The answer to `op`, also when the writer thread sends it later.
fn finish(r: &mut Rig, op: PhoneOp) -> Response {
    let mut messages = r.ask(op);
    let started = Instant::now();
    loop {
        let answer = messages.iter().find_map(|m| match m {
            Msg::Json(terminator_relay_proto::app::DaemonMessage::Response(r)) => Some(r.clone()),
            _ => None,
        });
        if let Some(answer) = answer {
            return answer;
        }
        assert!(started.elapsed() < Duration::from_secs(5), "no response");
        std::thread::sleep(Duration::from_millis(10));
        messages = r.tick(0);
    }
}

fn allow_shown(r: &mut Rig, notice: &str, event_seq: u64, hash: [u8; 32]) -> Response {
    let auth = details_auth(r, notice, event_seq, hash);
    let op = PhoneOp::Allow {
        notice: notice.into(),
        event_seq,
        auth,
        details: permission::encode_hash(&hash),
    };
    finish(r, op)
}

fn allow_summary(r: &mut Rig, notice: &str, event_seq: u64) -> Response {
    let op = PhoneOp::Allow {
        notice: notice.into(),
        event_seq,
        auth: plain_auth(r, true, notice, event_seq),
        details: String::new(),
    };
    finish(r, op)
}

fn deny(r: &mut Rig, notice: &str, event_seq: u64) -> Response {
    let op = PhoneOp::Deny {
        notice: notice.into(),
        event_seq,
        auth: plain_auth(r, false, notice, event_seq),
    };
    finish(r, op)
}

fn hash_of(details: &Details) -> [u8; 32] {
    permission::hash(&details.tool, &details.fields)
}

fn code(response: &Response) -> Option<&str> {
    response.error.as_deref()
}

/// Sessions whose open prompt still keeps its full details.
fn kept(r: &Rig) -> usize {
    relock(&r.f.shared.remote_relay.gate)
        .detailed_sessions()
        .len()
}

#[test]
fn a_two_kib_edit_is_allowed_with_the_hash_of_what_the_phone_showed() {
    let mut r = waiting(edit("k1", 2048));
    let (notice, offer) = offered(&mut r);
    assert!(offer.details);
    assert!(offer.truncated, "an app without details offers no Allow");
    let caps = response(&r.ask(PhoneOp::List)).capabilities.clone();
    assert!(caps.unwrap().iter().any(|c| c == permission::CAPABILITY));

    let answer = fetch(&mut r, &notice, offer.event_seq);
    let details = *answer.details.expect("details");
    assert_eq!(
        (details.tool.as_str(), details.event_seq),
        ("Edit", offer.event_seq)
    );
    let names: Vec<&str> = details.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["file_path", "old_string", "new_string"]);
    assert_eq!(details.fields[2].value.len(), 2048);

    let allowed = allow_shown(&mut r, &notice, offer.event_seq, hash_of(&details));
    assert!(allowed.ok, "{allowed:?}");
    assert_eq!(r.f.wait_typed(1), b"1");
    assert_eq!(kept(&r), 0, "the answer ends the prompt and its details");
    let again = fetch(&mut r, &notice, offer.event_seq);
    assert_eq!(code(&again), Some(error_code::STALE));
}

#[test]
fn a_wrong_or_missing_hash_or_a_mixed_signature_types_nothing() {
    let mut r = waiting(edit("k1", 2048));
    let (notice, offer) = offered(&mut r);
    let seq = offer.event_seq;
    let details = *fetch(&mut r, &notice, seq).details.unwrap();
    let hash = hash_of(&details);

    let mut other = details.clone();
    other.fields[2].value.push('x');
    let wrong = allow_shown(&mut r, &notice, seq, hash_of(&other));
    assert_eq!(code(&wrong), Some(error_code::DETAILS));
    let missing = allow_summary(&mut r, &notice, seq);
    assert_eq!(code(&missing), Some(error_code::TRUNCATED));

    // The signature of one form with the fields of the other.
    let summary_signature = PhoneOp::Allow {
        notice: notice.clone(),
        event_seq: seq,
        auth: plain_auth(&r, true, &notice, seq),
        details: permission::encode_hash(&hash),
    };
    let answer = finish(&mut r, summary_signature);
    assert_eq!(code(&answer), Some(error_code::AUTH));
    let removed_hash = PhoneOp::Allow {
        notice: notice.clone(),
        event_seq: seq,
        auth: details_auth(&r, &notice, seq, hash),
        details: String::new(),
    };
    let answer = finish(&mut r, removed_hash);
    assert_eq!(code(&answer), Some(error_code::AUTH));
    assert_eq!(r.f.typed().len(), 0);

    // The refusals did not use the prompt.
    assert!(deny(&mut r, &notice, seq).ok);
    assert_eq!(r.f.wait_typed(1), b"\x1b");
}

#[test]
fn details_replaced_by_a_newer_request_are_stale() {
    let mut r = waiting(edit("k1", 2048));
    let (old_notice, old) = offered(&mut r);
    let shown = *fetch(&mut r, &old_notice, old.event_seq).details.unwrap();
    let close = PromptSignal::Close { key: "k1".into() };
    hook(&r, "e3", AgentState::Running, Some(close));
    assert_eq!(kept(&r), 0, "a closed prompt keeps nothing");
    hook(
        &r,
        "e4",
        AgentState::WaitingPermission,
        Some(edit("k2", 1024)),
    );
    let (notice, new) = offered(&mut r);
    assert_ne!(new.event_seq, old.event_seq);

    // The old event, and the old text under the new event.
    let hash = hash_of(&shown);
    for id in [&old_notice, &notice] {
        let refused = allow_shown(&mut r, id, old.event_seq, hash);
        assert_eq!(code(&refused), Some(error_code::STALE));
        let refused = fetch(&mut r, id, old.event_seq);
        assert_eq!(code(&refused), Some(error_code::STALE));
    }
    let refused = allow_shown(&mut r, &notice, new.event_seq, hash);
    assert_eq!(code(&refused), Some(error_code::DETAILS));
    assert_eq!(r.f.typed().len(), 0);
}

#[test]
fn details_over_the_limit_or_with_hidden_text_leave_deny_only() {
    let raw = |value: String| PromptSignal::Open {
        key: "k1".into(),
        tool: "Edit".into(),
        summary: "/repo/src/main.rs".into(),
        truncated: Some(true),
        complete: false,
        details: vec![Field {
            name: "new_string".into(),
            value,
        }],
    };
    let mut menu = edit("k1", 100);
    if let PromptSignal::Open { tool, .. } = &mut menu {
        *tool = "ExitPlanMode".into();
    }
    for signal in [
        edit("k1", permission::MAX_BYTES),
        // A helper that does not follow the limits.
        raw("x".repeat(permission::MAX_BYTES)),
        raw("safe\u{202e}text".into()),
        menu,
    ] {
        let mut r = waiting(signal);
        let (notice, offer) = offered(&mut r);
        assert!(!offer.details && offer.truncated);
        assert_eq!(kept(&r), 0);
        let refused = fetch(&mut r, &notice, offer.event_seq);
        assert_eq!(code(&refused), Some(error_code::DETAILS));
        let refused = allow_shown(&mut r, &notice, offer.event_seq, [1; 32]);
        assert_eq!(code(&refused), Some(error_code::DETAILS));
        let refused = allow_summary(&mut r, &notice, offer.event_seq);
        assert_eq!(code(&refused), Some(error_code::TRUNCATED));
        assert_eq!(r.f.typed().len(), 0);
        assert!(deny(&mut r, &notice, offer.event_seq).ok);
        assert_eq!(r.f.wait_typed(1), b"\x1b");
    }
}

#[test]
fn details_requests_are_rate_limited() {
    // The largest escaped answer still fits.
    let mut r = waiting(edit("k1", 8000));
    let (notice, offer) = offered(&mut r);
    for _ in 0..12 {
        let answer = fetch(&mut r, &notice, offer.event_seq);
        assert!(answer.ok && answer.details.is_some(), "{answer:?}");
    }
    let limited = fetch(&mut r, &notice, offer.event_seq);
    assert_eq!(code(&limited), Some(error_code::LIMIT));
}

#[test]
fn later_input_the_session_end_or_a_disabled_relay_removes_the_details() {
    let mut r = waiting(edit("k1", 2048));
    let (notice, offer) = offered(&mut r);
    assert_eq!(kept(&r), 1);
    let runtime = r.f.shared.runtime("s1").unwrap();
    r.f.shared.forward_input(&runtime, b"x").unwrap();
    let refused = fetch(&mut r, &notice, offer.event_seq);
    assert_eq!(code(&refused), Some(error_code::STALE));
    let _ = r.ask(PhoneOp::List);
    assert_eq!(kept(&r), 0, "input after the prompt");

    let mut r = waiting(edit("k1", 2048));
    relock(&r.f.shared.sessions).remove("s1");
    let _ = r.ask(PhoneOp::List);
    assert_eq!(kept(&r), 0, "the session ended");

    let r = rig(Scope::Notices, false);
    relock(&r.f.shared.state).settings.remote_relay.enabled = false;
    hook(
        &r,
        "e1",
        AgentState::WaitingPermission,
        Some(edit("k1", 2048)),
    );
    assert_eq!(kept(&r), 0, "no iPhone can ask for them");
}

/// Files under `dir` that contain the marker of the edit.
fn files_with_marker(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_with_marker(&path, found);
        } else if std::fs::read(&path).is_ok_and(|bytes| {
            bytes
                .windows(MARKER.len())
                .any(|part| part == MARKER.as_bytes())
        }) {
            found.push(path);
        }
    }
}

#[test]
fn details_are_not_in_a_push_the_list_the_logs_or_the_saved_state() {
    let mut r = rig(Scope::Notices, false);
    r.include_text = true;
    relock(&r.f.shared.state).settings.remote_relay.include_text = true;
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    assert!(response(&r.ask(token)).ok);
    hook(&r, "e1", AgentState::Running, None);
    hook(
        &r,
        "e2",
        AgentState::WaitingPermission,
        Some(edit("k1", 2048)),
    );
    let _ = r.tick(10_000);
    let pushed = r.relay.pushes.last().expect("a push").clone();
    let alert = open_push(&r.f, &r.relay, &r.key, &pushed);
    assert!(alert.body.is_some(), "notice text is on");
    assert!(!format!("{alert:?}").contains(MARKER));

    let list = r.ask(PhoneOp::List);
    let items = serde_json::to_string(&response(&list).items).unwrap();
    assert!(items.contains("\"details\":true") && !items.contains(MARKER));

    let (notice, offer) = offered(&mut r);
    let details = *fetch(&mut r, &notice, offer.event_seq).details.unwrap();
    assert!(details.fields[2].value.contains(MARKER));
    assert!(allow_shown(&mut r, &notice, offer.event_seq, hash_of(&details)).ok);
    let state = serde_json::to_string(&*relock(&r.f.shared.state)).unwrap();
    assert!(!state.contains(MARKER));

    r.f.shared.persist().unwrap();
    let data = r.f.shared.paths.data.clone();
    let log = std::fs::read_to_string(data.join("relay-audit.log")).unwrap();
    assert!(log.contains("\"permission_details\""), "{log}");
    let mut found = Vec::new();
    files_with_marker(&data, &mut found);
    assert!(found.is_empty(), "{found:?}");
}
