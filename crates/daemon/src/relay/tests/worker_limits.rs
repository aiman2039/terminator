//! Limits and audit lines of the operations the relay worker runs itself.
use super::terminal::{Rig, response, rig};
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::PhoneOp;

fn error(r: &mut Rig, op: PhoneOp) -> Option<String> {
    response(&r.ask(op)).error.clone()
}

fn audit_log(r: &Rig) -> String {
    std::fs::read_to_string(r.f.shared.paths.data.join("relay-audit.log")).unwrap_or_default()
}

#[test]
fn good_list_and_ping_answers_leave_no_audit_line() {
    let mut r = rig(Scope::View, true);
    for _ in 0..5 {
        assert_eq!(error(&mut r, PhoneOp::List), None);
        assert_eq!(error(&mut r, PhoneOp::Ping), None);
    }
    let log = audit_log(&r);
    assert!(!log.contains("\"list\"") && !log.contains("\"ping\""));
}

#[test]
fn repeated_refusals_of_a_phone_are_merged_with_a_count() {
    let mut r = rig(Scope::Notices, true);
    for _ in 0..30 {
        assert_eq!(
            error(&mut r, PhoneOp::HostsInfo).as_deref(),
            Some("forbidden")
        );
    }
    for _ in 0..20 {
        assert_eq!(error(&mut r, PhoneOp::HostsInfo).as_deref(), Some("limit"));
    }
    let activity = r.f.shared.remote_relay.status().activity;
    let refused: Vec<&str> = activity
        .iter()
        .filter(|entry| entry.event == "refused")
        .map(|entry| entry.detail.as_str())
        .collect();
    assert_eq!(
        refused,
        ["forbidden (repeated 29 times)", "limit (repeated 19 times)"]
    );
    assert_eq!(audit_log(&r).matches("\"refused\"").count(), 2);
}

#[test]
fn normal_app_use_stays_below_the_limits() {
    let mut r = rig(Scope::View, true);
    // A busy minute: far more than the app's 20 s and 4 s polls.
    for _ in 0..12 {
        assert_eq!(error(&mut r, PhoneOp::HostsInfo), None);
        assert_eq!(error(&mut r, PhoneOp::SwarmList), None);
        assert_eq!(error(&mut r, PhoneOp::ReviewCancel { request: 1 }), None);
    }
    for _ in 0..3 {
        assert_eq!(error(&mut r, PhoneOp::SwarmList), None);
    }
    assert_eq!(error(&mut r, PhoneOp::SwarmList).as_deref(), Some("limit"));
}

#[test]
fn apns_tokens_have_a_limit() {
    let mut r = rig(Scope::Notices, true);
    let op = PhoneOp::Apns {
        token: "ab".repeat(32),
    };
    for _ in 0..6 {
        assert_eq!(error(&mut r, op.clone()), None);
    }
    assert_eq!(error(&mut r, op.clone()).as_deref(), Some("limit"));
    let later = response(&r.ask_at(op, 10_500)).error.clone();
    assert_eq!(later, None, "the window slides");
}

#[test]
fn review_cancel_needs_view_scope() {
    let mut notices = rig(Scope::Notices, true);
    assert_eq!(
        error(&mut notices, PhoneOp::ReviewCancel { request: 1 }).as_deref(),
        Some("forbidden")
    );
    let mut view = rig(Scope::View, true);
    assert_eq!(error(&mut view, PhoneOp::ReviewCancel { request: 1 }), None);
}
