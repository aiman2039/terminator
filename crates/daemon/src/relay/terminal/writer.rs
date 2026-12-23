//! The per-session writer thread: queued writes, cancellation checks and
//! the permission reservation rollback.
// sarah-allow-file(large_file): writer thread, queue and permission rollback share one lock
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
/// Longest wait of a permission key for a PTY with a full input buffer.
const READY_WAIT: Duration = Duration::from_millis(250);
#[cfg(unix)]
const READY_POLL: Duration = Duration::from_millis(10);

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
    close_writer(&shared, &session, id);
    drain_queued(&shared, &runtime, &rx);
}

/// Finishes queued permission and reply jobs when the writer stops before them.
fn drain_queued(shared: &Weak<Shared>, runtime: &Weak<Mutex<Runtime>>, rx: &mpsc::Receiver<Job>) {
    while let Ok(job) = rx.try_recv() {
        if job.permission.is_some() {
            if let Some(shared) = shared.upgrade() {
                if let Some(runtime) = runtime.upgrade() {
                    rollback_permission(&shared, &runtime, &job);
                }
                finish_permission(&shared, &job, false);
            }
        } else if matches!(&job.origin, Origin::Reply { .. })
            && let Some(shared) = shared.upgrade()
        {
            finish_reply(&shared, &job, false);
        }
    }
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

/// Removes this writer before draining, so new jobs spawn a new writer.
fn close_writer(shared: &Weak<Shared>, session: &str, id: u64) {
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
        finish_reply(&shared, &job, false);
        return false;
    };
    let mut keep = true;
    let mut ok = true;
    for part in &job.parts {
        if !may_write(&shared, &runtime, &job, None) {
            ok = false;
            break;
        }
        if let Origin::Reply { notice, .. } = &job.origin {
            match shared.forward_remote_reply(
                &runtime,
                &job.session,
                notice,
                AgentState::WaitingInput,
                part,
            ) {
                Ok(true) => {}
                Ok(false) => {
                    ok = false;
                    break;
                }
                Err(crate::server::NoticeReplyError::Input) => {
                    keep = false;
                    ok = false;
                    break;
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        } else {
            let expect = job
                .expect
                .as_ref()
                .map(|state| (job.session.as_str(), *state));
            match shared.forward_remote_input(&runtime, part, expect) {
                Ok(true) => {}
                Ok(false) => {
                    ok = false;
                    break;
                }
                Err(_) => {
                    keep = false;
                    ok = false;
                    break;
                }
            }
        }
    }
    if job.reserved {
        release_reservation(&shared, &runtime);
    }
    if matches!(&job.origin, Origin::Reply { .. }) {
        finish_reply(&shared, &job, ok);
    }
    keep
}

/// Waits until the PTY takes input without blocking, for at most `wait`. The
/// caller holds the PTY writer lock, so no other write can use the room up.
#[cfg(unix)]
fn takes_input(runtime: &Mutex<Runtime>, wait: Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        let ready = {
            let rt = relock(runtime);
            if rt.ended || rt.closing {
                return false;
            }
            rt.master
                .as_raw_fd()
                .is_some_and(terminator_sys::write_ready)
        };
        if ready {
            return true;
        }
        if start.elapsed() >= wait {
            return false;
        }
        std::thread::sleep(READY_POLL);
    }
}

/// `ConPTY` has no readiness check: the key write can wait there.
#[cfg(not(unix))]
fn takes_input(_runtime: &Mutex<Runtime>, _wait: Duration) -> bool {
    true
}

/// Rechecks a permission reservation with the PTY writer lock first, then
/// the session and device commit locks, and writes its key before release.
/// Hooks and Revoke wait on the last two, so a PTY that takes no input is
/// given up before they are taken: nothing is typed and the prompt opens
/// again. After a write error the prompt stays used.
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
    if !takes_input(runtime, READY_WAIT) {
        drop(writer);
        rollback_permission(shared, runtime, &job);
        finish_permission(shared, &job, false);
        return true;
    }
    let session_lock = shared.remote_relay.session_lock(&job.session);
    let session = relock(&session_lock);
    let Ok(device_lock) = shared.remote_relay.lock_device_authorization(&job.device) else {
        drop(writer);
        drop(session);
        rollback_permission(shared, runtime, &job);
        finish_permission(shared, &job, false);
        return true;
    };
    let allowed = {
        let gate = relock(&shared.remote_relay.gate);
        may_write(shared, runtime, &job, Some(&gate))
    } && takes_input(runtime, Duration::ZERO);
    if !allowed {
        drop(writer);
        drop(device_lock);
        drop(session);
        rollback_permission(shared, runtime, &job);
        finish_permission(shared, &job, false);
        return true;
    }
    let (ok, written) = write_key(&mut *writer, &job.parts);
    drop(writer);
    drop(device_lock);
    drop(session);
    if !ok && !written {
        rollback_permission(shared, runtime, &job);
    } else {
        release_reservation(shared, runtime);
        if ok {
            crate::relay::ops::record_answer(
                shared,
                &permission.notice,
                permission.allow,
                &permission.device_name,
            );
        }
    }
    finish_permission(shared, &job, ok);
    ok
}

fn write_key(writer: &mut dyn Write, parts: &[Vec<u8>]) -> (bool, bool) {
    let mut written = false;
    for part in parts {
        let mut rest = part.as_slice();
        while !rest.is_empty() {
            match writer.write(rest) {
                Ok(0) => return (false, written),
                Ok(n) => {
                    written = true;
                    let Some(tail) = rest.get(n..) else {
                        return (false, written);
                    };
                    rest = tail;
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return (false, written),
            }
        }
        if writer.flush().is_err() {
            return (false, written);
        }
    }
    (true, written)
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

/// Sends the final reply response to the waiting relay phone.
fn finish_reply(shared: &Shared, job: &Job, ok: bool) {
    let Origin::Reply { peer, request, .. } = &job.origin else {
        return;
    };
    if *peer == [0; 16] {
        return;
    }
    let response = if ok {
        Response::ok(*request)
    } else {
        Response::error(*request, error_code::STALE)
    };
    if let Ok(bytes) = DaemonMessage::Response(response).encode() {
        let mut hub = relock(&shared.remote_relay.hub);
        hub.send(*peer, bytes);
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
    let store = relock(&shared.remote_relay.store);
    if store.find(&job.device).is_none() {
        return false;
    }
    if matches!(&job.origin, Origin::Term { .. } | Origin::Chat { .. }) {
        !shared.remote_relay.policy_blocks_terminal() && store.scope(&job.device) >= Scope::Control
    } else {
        true
    }
}

fn notice_allowed(shared: &Shared, job: &Job) -> bool {
    let Origin::Reply { notice, .. } = &job.origin else {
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
    let newest = host::root_agent(&state, &job.session).is_some_and(|agent| {
        agent.invocation_id == permission.invocation && agent.state == AgentState::WaitingPermission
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
pub(crate) fn test_write(shared: &Weak<Shared>, runtime: &Weak<Mutex<Runtime>>, job: Job) -> bool {
    write(shared, runtime, job)
}

#[cfg(test)]
pub(crate) fn test_drain_queued(
    shared: &Weak<Shared>,
    runtime: &Weak<Mutex<Runtime>>,
    rx: &mpsc::Receiver<Job>,
) {
    drain_queued(shared, runtime, rx);
}

#[cfg(test)]
pub(crate) fn test_detach_writer(shared: &Weak<Shared>, session: &str) -> Option<u64> {
    let shared = shared.upgrade()?;
    let mut hub = relock(&shared.remote_relay.hub);
    hub.writers.remove(session).map(|writer| writer.id)
}
