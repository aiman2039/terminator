//! Permission writer queue tests: dropped jobs, drained queues and writes.
use super::shared_fixture;
use crate::relay::gate::HookMark;
use crate::relay::terminal::{
    Job, Origin, Pending, PermissionJob, test_detach_writer, test_drain_queued, test_write,
};
use crate::server::relock;
use std::sync::{Arc, mpsc};
use terminator_core::AgentState;
use terminator_core::remote_relay::PromptSignal;
use terminator_relay_proto::app::{DaemonMessage, Response};

fn prompt(
    shared: &Arc<crate::server::Shared>,
    invocation: &str,
    notice: &str,
) -> (u64, crate::relay::gate::Ticket) {
    let open = PromptSignal::Open {
        key: "k".into(),
        tool: "Bash".into(),
        summary: "cmd".into(),
        truncated: Some(false),
        complete: true,
        details: Vec::new(),
    };
    let mut gate = relock(&shared.remote_relay.gate);
    gate.on_hook(&HookMark {
        session: "s1",
        invocation,
        state: AgentState::WaitingPermission,
        request_id: None,
        root: true,
        signal: Some(&open),
        fresh: true,
    });
    let shown = gate.permission(notice, ("s1", invocation), 0).unwrap();
    let ticket = gate
        .take(notice, ("s1", invocation), (shown.event_seq, 0, true))
        .unwrap();
    (ticket.last(), ticket)
}

fn job(shared: &Arc<crate::server::Shared>, invocation: &str, notice: &str, request: u64) -> Job {
    let (last, ticket) = prompt(shared, invocation, notice);
    Job {
        parts: vec![b"1".to_vec()],
        device: "phone".into(),
        session: "s1".into(),
        expect: Some(AgentState::WaitingPermission),
        origin: Origin::Permission,
        stop: (0, 0),
        reserved: true,
        permission: Some(PermissionJob {
            notice: notice.into(),
            invocation: invocation.into(),
            allow: true,
            device_name: "phone".into(),
            run_last: last,
            tick: 0,
            previous_input: 0,
            ticket,
            peer: [7; 16],
            request,
            done: None,
        }),
    }
}

#[test]
fn draining_the_writer_finishes_each_queued_permission_job() {
    let (_dir, shared) = shared_fixture();
    let runtime = shared.runtime("s1").unwrap();
    let weak_runtime = Arc::downgrade(&runtime);
    let (tx, rx) = mpsc::sync_channel(4);
    tx.send(job(&shared, "inv-a", "n1", 9)).unwrap();
    tx.send(job(&shared, "inv-b", "n2", 10)).unwrap();
    drop(tx);
    test_drain_queued(&Arc::downgrade(&shared), &weak_runtime, &rx);
    let gate = relock(&shared.remote_relay.gate);
    assert!(!gate.reserved(("s1", "inv-a"), 1));
    assert!(!gate.reserved(("s1", "inv-b"), 2));
    drop(gate);
    let out = relock(&shared.remote_relay.hub).take_out();
    let stale = out
        .iter()
        .filter(|(_, bytes)| {
            matches!(
                DaemonMessage::decode(bytes),
                Ok(DaemonMessage::Response(Response { ok: false, .. }))
            )
        })
        .count();
    assert_eq!(stale, 2, "each queued job gets a stale response");
}

#[test]
fn a_dropped_permission_job_finishes_the_gate_and_sends_stale() {
    let (_dir, shared) = shared_fixture();
    let job = job(&shared, "inv", "n1", 9);
    let last = job.permission.as_ref().unwrap().run_last;
    let runtime = relock(&shared.sessions).remove("s1").unwrap();
    let weak = Arc::downgrade(&runtime);
    drop(runtime);
    assert!(!test_write(&Arc::downgrade(&shared), &weak, job));
    assert!(!relock(&shared.remote_relay.gate).reserved(("s1", "inv"), last));
    let out = relock(&shared.remote_relay.hub).take_out();
    assert!(out.iter().any(|(_, bytes)| matches!(
        DaemonMessage::decode(bytes),
        Ok(DaemonMessage::Response(Response {
            id: 9,
            ok: false,
            ..
        }))
    )));
}

#[test]
fn a_closed_writer_is_replaced_for_new_jobs() {
    let (_dir, shared) = shared_fixture();
    let pending = || Pending {
        parts: vec![b"ok".to_vec()],
        device: String::new(),
        session: "s1".into(),
        expect: None,
        origin: Origin::Reply {
            notice: "n1".into(),
            peer: [0; 16],
            request: 0,
        },
        reserved: false,
        permission: None,
    };
    relock(&shared.remote_relay.hub)
        .enqueue(&shared, pending())
        .unwrap();
    let first = test_detach_writer(&Arc::downgrade(&shared), "s1").expect("first writer");
    relock(&shared.remote_relay.hub)
        .enqueue(&shared, pending())
        .unwrap();
    let second = test_detach_writer(&Arc::downgrade(&shared), "s1").expect("new writer");
    assert_ne!(first, second, "a closed writer is replaced");
}
