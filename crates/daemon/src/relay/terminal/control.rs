//! Full control: one controlling phone per session, typed keys, and the
//! per-session writer thread. The relay worker never writes to a PTY: a
//! full PTY input buffer must not stall output to the phones.
use std::collections::VecDeque;
use std::sync::Arc;
use terminator_core::AgentState;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonEvent, error_code};
use terminator_relay_proto::term::binary::Input;
use terminator_relay_proto::term::{Mode, error_code as term_code};

use super::stream::Body;
use super::writer::Writer;
use super::{Caller, Env, Hub, allowed, host};
use crate::relay::gate::Ticket;
use crate::server::Shared;

/// Typed-key frames per stream per second.
const INPUTS_PER_SECOND: usize = 50;
const SECOND_MS: u64 = 1000;

/// What a queued write is bound to.
pub(crate) enum Origin {
    /// Keys or paste on a controlling terminal stream.
    Term { stream: u32, epoch: u64 },
    /// Chat composer text on a chat stream.
    Chat { stream: u32 },
    /// A free text reply to one waiting notice.
    Reply {
        notice: String,
        /// The relay peer and request id that wait for the final response.
        peer: [u8; 16],
        request: u64,
    },
    /// An allow or deny key that the permission gate already reserved.
    Permission,
}

/// One permission key reservation, with what an undo needs.
pub(crate) struct PermissionJob {
    pub notice: String,
    pub invocation: String,
    pub allow: bool,
    pub device_name: String,
    pub run_last: u64,
    pub tick: u64,
    pub previous_input: u64,
    pub ticket: Ticket,
    /// The relay peer and request id that wait for the final response.
    pub peer: [u8; 16],
    pub request: u64,
    /// Test callers wait for the final result on this channel.
    pub done: Option<std::sync::mpsc::SyncSender<Result<(), ()>>>,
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
    /// The permission gate reservation of a permission key.
    pub permission: Option<PermissionJob>,
}

/// One queued write: its byte runs in order, and the checks it needs before
/// each PTY write.
pub(crate) struct Job {
    pub parts: Vec<Vec<u8>>,
    pub device: String,
    pub session: String,
    pub expect: Option<AgentState>,
    pub origin: Origin,
    /// `(all_stops, device_stops)` at queue time; a Stop cancels the job.
    pub stop: (u64, u64),
    pub reserved: bool,
    pub permission: Option<PermissionJob>,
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
        if self
            .writers
            .get(session)
            .is_some_and(|writer| !writer.is_alive())
        {
            self.writers.remove(session);
        }
        if !self.writers.contains_key(session) {
            let runtime = host::live_runtime(shared, session)?;
            let id = self.next_writer.saturating_add(1);
            let writer = Writer::spawn(shared, &runtime, session.to_owned(), id)?;
            self.next_writer = id;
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
            permission: pending.permission,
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
                permission: None,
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

    #[cfg(test)]
    pub(crate) fn writer_count(&self) -> usize {
        self.writers.len()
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
