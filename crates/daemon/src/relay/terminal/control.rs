//! Full control: one controlling phone per session, typed keys, and the
//! per-session writer thread. The relay worker never writes to a PTY: a
//! full PTY input buffer must not stall output to the phones.
use std::collections::VecDeque;
use std::io::Write;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use terminator_core::AgentState;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonEvent, error_code};
use terminator_relay_proto::term::binary::Input;
use terminator_relay_proto::term::{Mode, error_code as term_code};

use super::stream::Body;
use super::{Caller, Env, Hub, allowed, host};
use crate::server::{Runtime, Shared, relock};

/// Typed-key frames per stream per second.
const INPUTS_PER_SECOND: usize = 50;
const SECOND_MS: u64 = 1000;
/// Writes waiting per session; more are dropped.
const QUEUE: usize = 256;

/// What a queued write is bound to.
#[derive(Clone, Copy)]
pub(crate) enum Origin {
    /// Keys or paste on a controlling terminal stream.
    Term { stream: u32, epoch: u64 },
    /// Chat composer text on a chat stream.
    Chat { stream: u32 },
    /// A free text reply to a waiting notice.
    Reply,
    /// An allow or deny key that the permission gate already reserved.
    Permission,
}

/// A write for the session writer queue.
pub(crate) struct Pending {
    pub parts: Vec<Vec<u8>>,
    /// The paired device that asked for the write; empty in unit fixtures.
    pub device: String,
    pub session: String,
    /// `Some(state)`: written only while the newest hook state of
    /// `session` is still `state`.
    pub expect: Option<AgentState>,
    pub origin: Origin,
    /// The caller already counted this write in `inputs_in_flight`.
    pub reserved: bool,
}

/// One queued write: its byte runs in order, and the checks it needs before
/// each PTY write.
pub(super) struct Job {
    pub parts: Vec<Vec<u8>>,
    pub device: String,
    pub session: String,
    pub expect: Option<AgentState>,
    pub origin: Origin,
    /// `(all_stops, device_stops)` at queue time; a Stop cancels the job.
    pub stop: (u64, u64),
    pub reserved: bool,
}

/// The writer thread of one session.
pub(super) struct Writer {
    tx: SyncSender<Job>,
}

impl Writer {
    pub(super) fn spawn(shared: &Arc<Shared>, runtime: &Arc<Mutex<Runtime>>) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel::<Job>(QUEUE);
        let shared = Arc::downgrade(shared);
        let runtime = Arc::downgrade(runtime);
        std::thread::Builder::new()
            .name("relay-input".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    if !write(&shared, &runtime, job) {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { tx })
    }

    /// Queues `job`; `false` when the queue is full or the thread ended.
    pub(super) fn send(&self, job: Job) -> bool {
        self.tx.try_send(job).is_ok()
    }
}

/// Writes one job; `false` ends the thread (session gone).
fn write(shared: &Weak<Shared>, runtime: &Weak<Mutex<Runtime>>, job: Job) -> bool {
    let (Some(shared), Some(runtime)) = (shared.upgrade(), runtime.upgrade()) else {
        return false;
    };
    let mut keep = true;
    for part in &job.parts {
        if !may_write(&shared, &runtime, &job) {
            break;
        }
        let result: Result<(), anyhow::Error> = if job.reserved {
            // The permission gate already reserved the input tick and count.
            let writer = Arc::clone(&relock(&runtime).writer);
            let mut writer = relock(&writer);
            writer
                .write_all(part)
                .and_then(|()| writer.flush())
                .map_err(anyhow::Error::from)
        } else {
            shared.forward_input(&runtime, part)
        };
        if result.is_err() {
            keep = false;
            break;
        }
    }
    if job.reserved {
        release_reservation(&shared, &runtime);
    }
    keep
}

/// The device, stream and agent state still allow this write.
fn may_write(shared: &Shared, runtime: &Arc<Mutex<Runtime>>, job: &Job) -> bool {
    {
        let rt = relock(runtime);
        if rt.ended || rt.closing {
            return false;
        }
    }
    {
        let hub = relock(&shared.remote_relay.hub);
        if hub.all_stops != job.stop.0
            || hub.stops.get(&job.device).copied().unwrap_or(0) != job.stop.1
        {
            return false;
        }
        match job.origin {
            Origin::Term { stream, epoch } => {
                let Some(stream) = hub.streams.get(&stream) else {
                    return false;
                };
                if stream.device != job.device
                    || stream.session != job.session
                    || stream.peer.is_none()
                {
                    return false;
                }
                match &stream.body {
                    Body::Term(term)
                        if term.mode == Mode::Control
                            && term.tap.is_some()
                            && term.epoch == epoch => {}
                    _ => return false,
                }
            }
            Origin::Chat { stream } => {
                let Some(stream) = hub.streams.get(&stream) else {
                    return false;
                };
                if stream.device != job.device
                    || stream.session != job.session
                    || stream.peer.is_none()
                    || !matches!(&stream.body, Body::Chat(_))
                {
                    return false;
                }
            }
            Origin::Reply | Origin::Permission => {}
        }
    }
    if !job.device.is_empty() {
        shared.remote_relay.refresh_store();
        let scope = {
            let store = relock(&shared.remote_relay.store);
            store.find(&job.device).map(|d| d.scope)
        };
        let Some(scope) = scope else {
            return false;
        };
        if matches!(job.origin, Origin::Term { .. } | Origin::Chat { .. }) && scope < Scope::Control
        {
            return false;
        }
    }
    if let Some(expect) = job.expect
        && host::agent_state(&relock(&shared.state), &job.session) != Some(expect)
    {
        return false;
    }
    true
}

fn release_reservation(shared: &Shared, runtime: &Arc<Mutex<Runtime>>) {
    let _operation = relock(&shared.terminal_operations);
    let mut rt = relock(runtime);
    rt.inputs_in_flight = rt.inputs_in_flight.saturating_sub(1);
}

impl Hub {
    /// Makes `session` free for a new controller: `busy` unless `take`,
    /// which turns the current controller into a viewer.
    pub(super) fn claim_control(
        &mut self,
        env: &Env<'_>,
        session: &str,
        take: bool,
    ) -> Result<(), &'static str> {
        let held = self.streams.iter_mut().find(|(_, s)| {
            s.session == session && matches!(&s.body, Body::Term(t) if t.mode == Mode::Control)
        });
        let Some((id, stream)) = held else {
            return Ok(());
        };
        if !take {
            return Err(term_code::BUSY);
        }
        let id = *id;
        let mut sized = false;
        if let Body::Term(term) = &mut stream.body {
            term.mode = Mode::View;
            term.epoch = term.epoch.saturating_add(1);
            sized = term.phone_sized;
            term.phone_sized = false;
        }
        let (peer, device) = (stream.peer, stream.device.clone());
        if let Some(peer) = peer {
            let event = DaemonEvent::TermMode {
                stream: id,
                mode: Mode::View,
            };
            self.event(peer, event);
        }
        self.audit(env, &device, ("take", session, "view"));
        if sized {
            self.restore_desktop_if_unowned(env.shared, session);
        }
        Ok(())
    }

    /// The writer of `session`, started on first use.
    pub(super) fn writer(&mut self, shared: &Arc<Shared>, session: &str) -> Option<&Writer> {
        if !self.writers.contains_key(session) {
            let runtime = host::live_runtime(shared, session)?;
            let writer = Writer::spawn(shared, &runtime)?;
            self.writers.insert(session.to_owned(), writer);
        }
        self.writers.get(session)
    }

    /// Queues one write on the session writer thread, never on the relay
    /// worker.
    pub(crate) fn enqueue(
        &mut self,
        shared: &Arc<Shared>,
        pending: Pending,
    ) -> Result<(), &'static str> {
        let stop = (
            self.all_stops,
            self.stops.get(&pending.device).copied().unwrap_or(0),
        );
        let session = pending.session.clone();
        let job = Job {
            parts: pending.parts,
            device: pending.device,
            session: pending.session,
            expect: pending.expect,
            origin: pending.origin,
            stop,
            reserved: pending.reserved,
        };
        match self.writer(shared, &session) {
            Some(writer) if writer.send(job) => Ok(()),
            Some(_) => Err(term_code::LIMIT),
            None => Err(error_code::NOT_FOUND),
        }
    }

    /// Typed keys of a controlling stream. Anything else is dropped: a
    /// view stream, an old or repeated `seq`, or more than the rate limit.
    pub(crate) fn input(&mut self, env: &Env<'_>, caller: Caller<'_>, plain: &[u8]) {
        let Ok(input) = Input::decode(plain) else {
            return;
        };
        if self.owned(caller, input.stream).is_err()
            || allowed(env, caller.device, Scope::Control).is_err()
        {
            return;
        }
        let Some(stream) = self.streams.get_mut(&input.stream) else {
            return;
        };
        let Body::Term(term) = &mut stream.body else {
            return;
        };
        if term.mode != Mode::Control
            || term.tap.is_none()
            || term.seq.is_some_and(|last| input.seq <= last)
        {
            return;
        }
        term.seq = Some(input.seq);
        if !under_rate(&mut term.inputs, env.now_ms) {
            self.audit(env, caller.device, ("refused", "", term_code::LIMIT));
            return;
        }
        term.last_key = Some(std::time::Instant::now());
        let session = stream.session.clone();
        let epoch = term.epoch;
        let queued = self.enqueue(
            env.shared,
            Pending {
                parts: vec![input.bytes],
                device: caller.device.to_owned(),
                session: session.clone(),
                expect: None,
                origin: Origin::Term {
                    stream: input.stream,
                    epoch,
                },
                reserved: false,
            },
        );
        if queued.is_err() {
            self.audit(env, caller.device, ("refused", &session, term_code::LIMIT));
        }
    }

    /// Stops the writer of `session` once no stream of it is left.
    pub(super) fn drop_writer(&mut self, session: &str) {
        if !self.streams.values().any(|s| s.session == session) {
            self.writers.remove(session);
        }
    }
}

/// Counts one frame in the last second; `false` above the limit.
fn under_rate(times: &mut VecDeque<u64>, now_ms: u64) -> bool {
    while times
        .front()
        .is_some_and(|at| now_ms.saturating_sub(*at) >= SECOND_MS)
    {
        times.pop_front();
    }
    if times.len() >= INPUTS_PER_SECOND {
        return false;
    }
    times.push_back(now_ms);
    true
}
