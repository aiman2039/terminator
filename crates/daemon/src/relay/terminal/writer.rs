//! The per-session writer thread: queued writes, cancellation checks and
//! the permission reservation rollback.
use std::io::Write;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use terminator_core::AgentState;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonMessage, Response, error_code};
use terminator_relay_proto::term::Mode;

use super::control::{Job, Origin};
use super::host;
use super::stream::Body;
use crate::relay::gate::Gate;
use crate::server::{Runtime, Shared, relock};

/// Writes waiting per session; more are dropped.
const QUEUE: usize = 256;
/// A writer with no stream of its session exits after this idle time.
const IDLE: Duration = Duration::from_millis(500);

/// The writer thread of one session.
pub(super) struct Writer {
    tx: SyncSender<Job>,
    id: u64,
    thread: std::thread::JoinHandle<()>,
}

impl Writer {
    pub(super) fn spawn(
        shared: &Arc<Shared>,
        runtime: &Arc<Mutex<Runtime>>,
        session: String,
        id: u64,
    ) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel::<Job>(QUEUE);
        let shared = Arc::downgrade(shared);
        let runtime = Arc::downgrade(runtime);
        let worker = Worker {
            shared,
            runtime,
            session,
            id,
        };
        let thread = std::thread::Builder::new()
            .name("relay-input".into())
            .spawn(move || run(worker, rx))
            .ok()?;
        Some(Self { tx, id, thread })
    }

    pub(super) fn is_alive(&self) -> bool {
        !self.thread.is_finished()
    }

    /// Queues `job`; `false` when the queue is full or the thread ended.
    pub(super) fn send(&self, job: Job) -> bool {
        self.tx.try_send(job).is_ok()
    }
}

struct Worker {
    shared: Weak<Shared>,
    runtime: Weak<Mutex<Runtime>>,
    session: String,
    id: u64,
}

fn run(worker: Worker, rx: mpsc::Receiver<Job>) {
    let Worker {
        shared,
        runtime,
        session,
        id,
    } = worker;
    let mut next: Option<Job> = None;
    loop {
        let job = if let Some(job) = next.take() {
            job
        } else {
            match rx.recv_timeout(IDLE) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => match try_retire(&shared, &session, &rx, id) {
                    Retire::Retired => break,
                    Retire::Keep => continue,
                    Retire::Next(job) => *job,
                },
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };
        if !write(&shared, &runtime, job) {
            break;
        }
        match try_retire(&shared, &session, &rx, id) {
            Retire::Retired => break,
            Retire::Keep => {}
            Retire::Next(job) => next = Some(*job),
        }
    }
    remove_writer(&shared, &session, id);
}

enum Retire {
    Retired,
    Keep,
    Next(Box<Job>),
}

/// Removes an idle writer when its session has no stream and no queued job.
fn try_retire(shared: &Weak<Shared>, session: &str, rx: &mpsc::Receiver<Job>, id: u64) -> Retire {
    let Some(shared) = shared.upgrade() else {
        return Retire::Retired;
    };
    let mut hub = relock(&shared.remote_relay.hub);
    if hub.streams.values().any(|stream| stream.session == session) {
        return Retire::Keep;
    }
    if let Ok(job) = rx.try_recv() {
        return Retire::Next(Box::new(job));
    }
    if hub
        .writers
        .get(session)
        .is_some_and(|writer| writer.id == id)
    {
        hub.writers.remove(session);
    }
    Retire::Retired
}

fn remove_writer(shared: &Weak<Shared>, session: &str, id: u64) {
    let Some(shared) = shared.upgrade() else {
        return;
    };
    let mut hub = relock(&shared.remote_relay.hub);
    if hub
        .writers
        .get(session)
        .is_some_and(|writer| writer.id == id)
    {
        hub.writers.remove(session);
    }
}

/// Writes one job; `false` ends the thread (session gone).
fn write(shared: &Weak<Shared>, runtime: &Weak<Mutex<Runtime>>, job: Job) -> bool {
    let Some(shared) = shared.upgrade() else {
        return false;
    };
    if job.permission.is_some() {
        let Some(runtime) = runtime.upgrade() else {
            finish_permission(&shared, &job, false);
            return false;
        };
        return write_permission(&shared, &runtime, job);
    }
    let Some(runtime) = runtime.upgrade() else {
        return false;
    };
    let mut keep = true;
    for part in &job.parts {
        if !may_write(&shared, &runtime, &job, None) {
            break;
        }
        if shared.forward_input(&runtime, part).is_err() {
            keep = false;
            break;
        }
    }
    if job.reserved {
        release_reservation(&shared, &runtime);
    }
    keep
}

/// Rechecks a permission reservation under the PTY writer lock and the
/// gate/authorization commit locks, then writes its key before release.
fn write_permission(shared: &Shared, runtime: &Arc<Mutex<Runtime>>, job: Job) -> bool {
    let Some(permission) = job.permission.as_ref() else {
        return false;
    };
    let writer = {
        let rt = relock(runtime);
        if rt.ended || rt.closing {
            drop(rt);
            rollback_permission(shared, runtime, &job);
            finish_permission(shared, &job, false);
            return true;
        }
        Arc::clone(&rt.writer)
    };
    let mut writer = relock(&writer);
    let gate = relock(&shared.remote_relay.gate);
    let Ok(authorization) = shared.remote_relay.lock_authorization() else {
        drop(gate);
        drop(writer);
        rollback_permission(shared, runtime, &job);
        finish_permission(shared, &job, false);
        return true;
    };
    if !may_write(shared, runtime, &job, Some(&gate)) {
        drop(authorization);
        drop(gate);
        drop(writer);
        rollback_permission(shared, runtime, &job);
        finish_permission(shared, &job, false);
        return true;
    }
    let mut ok = true;
    for part in &job.parts {
        if writer
            .write_all(part)
            .and_then(|()| writer.flush())
            .is_err()
        {
            ok = false;
            break;
        }
    }
    drop(authorization);
    drop(gate);
    drop(writer);
    release_reservation(shared, runtime);
    if ok {
        crate::relay::ops::record_answer(
            shared,
            &permission.notice,
            permission.allow,
            &permission.device_name,
        );
    }
    finish_permission(shared, &job, ok);
    ok
}

fn finish_permission(shared: &Shared, job: &Job, ok: bool) {
    let Some(permission) = &job.permission else {
        return;
    };
    {
        let mut gate = relock(&shared.remote_relay.gate);
        gate.finish((&job.session, &permission.invocation), permission.run_last);
    }
    if let Some(done) = &permission.done {
        let _ = done.send(if ok { Ok(()) } else { Err(()) });
        return;
    }
    let response = if ok {
        Response::ok(permission.request)
    } else {
        Response::error(permission.request, error_code::STALE)
    };
    if let Ok(bytes) = DaemonMessage::Response(response).encode() {
        let mut hub = relock(&shared.remote_relay.hub);
        hub.send(permission.peer, bytes);
    }
}

/// The device, stream, notice, agent state and gate still allow this write.
fn may_write(
    shared: &Shared,
    runtime: &Arc<Mutex<Runtime>>,
    job: &Job,
    gate: Option<&Gate>,
) -> bool {
    runtime_open(runtime)
        && origin_allowed(shared, job)
        && device_allowed(shared, job)
        && notice_allowed(shared, job)
        && permission_allowed(shared, runtime, job, gate)
        && expect_allowed(shared, job)
}

fn runtime_open(runtime: &Arc<Mutex<Runtime>>) -> bool {
    let rt = relock(runtime);
    !rt.ended && !rt.closing
}

fn origin_allowed(shared: &Shared, job: &Job) -> bool {
    let hub = relock(&shared.remote_relay.hub);
    if hub.all_stops != job.stop.0 || hub.stops.get(&job.device).copied().unwrap_or(0) != job.stop.1
    {
        return false;
    }
    match &job.origin {
        Origin::Term { stream, epoch } => {
            let Some(stream) = hub.streams.get(stream) else {
                return false;
            };
            if stream.device != job.device || stream.session != job.session || stream.peer.is_none()
            {
                return false;
            }
            matches!(
                &stream.body,
                Body::Term(term)
                    if term.mode == Mode::Control
                        && term.tap.is_some()
                        && term.epoch == *epoch
            )
        }
        Origin::Chat { stream } => {
            let Some(stream) = hub.streams.get(stream) else {
                return false;
            };
            stream.device == job.device
                && stream.session == job.session
                && stream.peer.is_some()
                && matches!(&stream.body, Body::Chat(_))
        }
        Origin::Reply { .. } | Origin::Permission => true,
    }
}

fn device_allowed(shared: &Shared, job: &Job) -> bool {
    if job.device.is_empty() {
        return true;
    }
    shared.remote_relay.refresh_store();
    let scope = {
        let store = relock(&shared.remote_relay.store);
        store.find(&job.device).map(|d| d.scope)
    };
    let Some(scope) = scope else {
        return false;
    };
    if matches!(&job.origin, Origin::Term { .. } | Origin::Chat { .. }) {
        scope >= Scope::Control
    } else {
        true
    }
}

fn notice_allowed(shared: &Shared, job: &Job) -> bool {
    let Origin::Reply { notice } = &job.origin else {
        return true;
    };
    let state = relock(&shared.state);
    crate::remote_reply::api::reply_session(&state, notice, AgentState::WaitingInput)
        .is_ok_and(|session| session == job.session)
}

fn permission_allowed(
    shared: &Shared,
    runtime: &Arc<Mutex<Runtime>>,
    job: &Job,
    gate: Option<&Gate>,
) -> bool {
    if !matches!(&job.origin, Origin::Permission) {
        return true;
    }
    let Some(permission) = &job.permission else {
        return false;
    };
    let Some(gate) = gate else {
        return false;
    };
    if !gate.reserved((&job.session, &permission.invocation), permission.run_last) {
        return false;
    }
    let same_input = relock(runtime).last_input == permission.tick;
    if !same_input {
        return false;
    }
    let state = relock(&shared.state);
    let same_notice = crate::remote_reply::api::permission_session(&state, &permission.notice)
        .is_ok_and(|session| session == job.session);
    let newest = state
        .agents
        .iter()
        .filter(|agent| agent.session_id == job.session)
        .max_by_key(|agent| agent.updated)
        .is_some_and(|agent| {
            agent.invocation_id == permission.invocation
                && agent.state == AgentState::WaitingPermission
        });
    same_notice && newest
}

fn expect_allowed(shared: &Shared, job: &Job) -> bool {
    job.expect.is_none_or(|expect| {
        host::agent_state(&relock(&shared.state), &job.session) == Some(expect)
    })
}

fn release_reservation(shared: &Shared, runtime: &Arc<Mutex<Runtime>>) {
    let _operation = relock(&shared.terminal_operations);
    let mut rt = relock(runtime);
    rt.inputs_in_flight = rt.inputs_in_flight.saturating_sub(1);
}

/// Restores a permission reservation that did not write its key.
fn rollback_permission(shared: &Shared, runtime: &Arc<Mutex<Runtime>>, job: &Job) {
    let Some(permission) = &job.permission else {
        release_reservation(shared, runtime);
        return;
    };
    let _operation = relock(&shared.terminal_operations);
    let run = (job.session.as_str(), permission.invocation.as_str());
    let mut gate = relock(&shared.remote_relay.gate);
    let last_input = relock(runtime).last_input;
    let can_rollback = gate.reserved(run, permission.run_last) && last_input == permission.tick;
    if can_rollback {
        gate.rollback(&permission.notice, run, permission.ticket.clone());
    }
    drop(gate);
    let mut rt = relock(runtime);
    if can_rollback && rt.last_input == permission.tick {
        rt.last_input = permission.previous_input;
    }
    rt.inputs_in_flight = rt.inputs_in_flight.saturating_sub(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::gate::HookMark;
    use terminator_core::remote_relay::PromptSignal;

    #[test]
    fn a_dropped_permission_job_finishes_the_gate_and_sends_stale() {
        let (_dir, shared) = crate::relay::tests::shared_fixture();
        let open = PromptSignal::Open {
            key: "k".into(),
            tool: "Bash".into(),
            summary: "cmd".into(),
        };
        let (last, ticket) = {
            let mut gate = relock(&shared.remote_relay.gate);
            gate.on_hook(&HookMark {
                session: "s1",
                invocation: "inv",
                state: AgentState::WaitingPermission,
                signal: Some(&open),
                fresh: true,
            });
            let prompt = gate.permission("n1", ("s1", "inv"), 0).unwrap();
            let ticket = gate
                .take("n1", ("s1", "inv"), (prompt.event_seq, 0))
                .unwrap();
            (ticket.last(), ticket)
        };
        let runtime = relock(&shared.sessions).remove("s1").unwrap();
        let weak = Arc::downgrade(&runtime);
        drop(runtime);
        let job = Job {
            parts: vec![b"1".to_vec()],
            device: "phone".into(),
            session: "s1".into(),
            expect: Some(AgentState::WaitingPermission),
            origin: Origin::Permission,
            stop: (0, 0),
            reserved: true,
            permission: Some(super::super::control::PermissionJob {
                notice: "n1".into(),
                invocation: "inv".into(),
                allow: true,
                device_name: "phone".into(),
                run_last: last,
                tick: 1,
                previous_input: 0,
                ticket,
                peer: [7; 16],
                request: 9,
                done: None,
            }),
        };
        assert!(!write(&Arc::downgrade(&shared), &weak, job));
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
}
