//! Swarm boards (`remote-swarm-v1`) through the real relay request path:
//! scope checks for reads, `swarm_changes`, and owner decisions.
use super::terminal::{Rig, response, rig};
use std::path::Path;
use terminator_core::remote_relay::Scope;
use terminator_core::swarm::{BoardConfig, DEFAULT_LEASE_SECS, EscalateInput, db, transitions};
use terminator_relay_proto::app::{PhoneOp, Response, error_code};
use terminator_relay_proto::term::Mode;

fn seed(data: &Path) {
    let cfg = BoardConfig {
        id: "swarm-phone".into(),
        name: "Phone Swarm".into(),
        goal: "Scope checks".into(),
        project_id: "p1".into(),
        project_path: data.to_path_buf(),
        lead_command: None,
        worker_command: "claude".into(),
        reviewer_command: None,
        max_workers: 1,
        lease_secs: DEFAULT_LEASE_SECS,
        auto_worktree: false,
        lead_session: None,
        created_at: terminator_core::now(),
        ended: false,
    };
    let dir = db::create_board(data, &cfg).unwrap();
    let mut conn = db::open_db(&dir).unwrap();
    transitions::escalate_decision(
        &mut conn,
        &EscalateInput {
            key: "ship",
            actor: "lead",
            question: "Ship today?\nOptions: ship | wait",
            recommendation: Some("ship"),
        },
    )
    .unwrap();
}

fn seeded(scope: Scope, terminal: bool) -> Rig {
    let r = rig(scope, terminal);
    seed(&r.f.shared.paths.data);
    r
}

fn ask(r: &mut Rig, op: PhoneOp) -> Response {
    response(&r.ask(op)).clone()
}

fn changes(since: u64) -> PhoneOp {
    PhoneOp::SwarmChanges {
        board: "swarm-phone".into(),
        since,
    }
}

/// What answering "ship" signs: the task and the SHA-256 of the answer.
const SHIP: &str =
    "swarm-phone/ship#e5d5b971139eefeb36d6edb9938fa246740c90da2003626487eb2d5d9646aec6";

/// A decision answering "ship" signed for `target` (normally [`SHIP`]).
fn decide_signed(r: &mut Rig, target: &str) -> PhoneOp {
    let (auth, open_ctr) = r.auth("swarm_decide", target, Mode::Control);
    PhoneOp::SwarmDecide {
        board: "swarm-phone".into(),
        task: "ship".into(),
        answer: "ship".into(),
        auth,
        open_ctr,
    }
}

fn decide(r: &mut Rig) -> PhoneOp {
    decide_signed(r, SHIP)
}

#[test]
fn swarm_changes_needs_terminal_access_and_view_scope() {
    for (scope, terminal) in [(Scope::Notices, true), (Scope::Control, false)] {
        let mut r = seeded(scope, terminal);
        let resp = ask(&mut r, changes(0));
        assert_eq!(resp.error.as_deref(), Some(error_code::UNSUPPORTED));
        assert!(resp.swarm_changes.is_none());
    }
}

#[test]
fn view_scope_reads_changes_and_hints_but_cannot_decide() {
    let mut r = seeded(Scope::View, true);
    let resp = ask(&mut r, changes(0));
    assert!(resp.ok, "{:?}", resp.error);
    let delta = resp.swarm_changes.unwrap();
    assert_eq!((delta.total, delta.tasks.len()), (1, 1));
    let task = delta.tasks.first().unwrap();
    assert_eq!(task.recommendation.as_deref(), Some("ship"));
    assert_eq!(task.options, vec!["ship".to_owned(), "wait".to_owned()]);

    let later = ask(&mut r, changes(delta.revision));
    assert_eq!(later.swarm_changes.unwrap().tasks.len(), 0);

    let snap = ask(
        &mut r,
        PhoneOp::SwarmSnapshot {
            board: "swarm-phone".into(),
        },
    );
    assert_eq!(snap.swarm_board.map(|b| b.revision), Some(delta.revision));

    let op = decide(&mut r);
    let refused = ask(&mut r, op);
    assert_eq!(refused.error.as_deref(), Some(error_code::UNSUPPORTED));
}

#[test]
fn control_scope_approves_the_recommendation() {
    let mut r = seeded(Scope::Control, true);
    let op = decide(&mut r);
    let approved = ask(&mut r, op);
    assert!(approved.ok, "{:?}", approved.error);
    let delta = ask(&mut r, changes(0)).swarm_changes.unwrap();
    let task = delta.tasks.first().unwrap();
    assert_eq!(task.state, "done");
    assert_eq!(task.result_note.as_deref(), Some("ship"));
    assert_eq!(task.options.len(), 0);
}

#[test]
fn a_swarm_write_needs_a_fresh_signature_for_its_target() {
    let mut r = seeded(Scope::Control, true);
    let unsigned = PhoneOp::SwarmDecide {
        board: "swarm-phone".into(),
        task: "ship".into(),
        answer: "ship".into(),
        auth: String::new(),
        open_ctr: 0,
    };
    assert_eq!(
        ask(&mut r, unsigned).error.as_deref(),
        Some(error_code::AUTH),
        "an older phone without a signature is refused"
    );
    let elsewhere = decide_signed(
        &mut r,
        "swarm-phone/other#e5d5b971139eefeb36d6edb9938fa246740c90da2003626487eb2d5d9646aec6",
    );
    assert_eq!(
        ask(&mut r, elsewhere).error.as_deref(),
        Some(error_code::AUTH),
        "a signature for another task does not carry over"
    );
    let no_text = decide_signed(&mut r, "swarm-phone/ship");
    assert_eq!(
        ask(&mut r, no_text).error.as_deref(),
        Some(error_code::AUTH),
        "the answer is signed too"
    );
    let other_text = decide_signed(
        &mut r,
        "swarm-phone/ship#716ecabb45ac6a88a049398fde2d3d5225c6dd3121ae9bbc5af457eb4baf056a",
    );
    assert_eq!(
        ask(&mut r, other_text).error.as_deref(),
        Some(error_code::AUTH),
        "a signature for another answer does not carry over"
    );
    let stop_sig = r.auth("swarm_stop", SHIP, Mode::Control);
    let wrong_kind = PhoneOp::SwarmDecide {
        board: "swarm-phone".into(),
        task: "ship".into(),
        answer: "ship".into(),
        auth: stop_sig.0,
        open_ctr: stop_sig.1,
    };
    assert_eq!(
        ask(&mut r, wrong_kind).error.as_deref(),
        Some(error_code::AUTH),
        "a signature for another operation does not carry over"
    );
    let op = decide(&mut r);
    let replay = op.clone();
    assert!(ask(&mut r, op).ok);
    assert_eq!(
        ask(&mut r, replay).error.as_deref(),
        Some(error_code::AUTH),
        "a counter is used once"
    );
    let caps = crate::relay::ops::capabilities(true);
    assert!(
        caps.iter()
            .any(|c| c == terminator_relay_proto::swarm::AUTH_CAPABILITY)
    );
}
