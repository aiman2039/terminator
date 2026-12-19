//! Full control: one controlling phone per session, typed keys, and the
//! per-session writer thread. The relay worker never writes to a PTY: a
//! full PTY input buffer must not stall output to the phones.
use std::collections::VecDeque;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use terminator_core::AgentState;
use terminator_relay_proto::app::DaemonEvent;
use terminator_relay_proto::term::binary::Input;
use terminator_relay_proto::term::{Mode, error_code as term_code};

use super::stream::Body;
use super::{Caller, Env, Hub, allowed, host};
use crate::server::{Runtime, Shared, relock};
use terminator_core::remote_relay::Scope;

/// Typed-key frames per stream per second.
const INPUTS_PER_SECOND: usize = 50;
const SECOND_MS: u64 = 1000;
/// Writes waiting per session; more are dropped.
const QUEUE: usize = 256;

/// One write: its bytes (already combined into one operation), and the
/// agent state it needs.
pub(super) struct Job {
    pub bytes: Vec<u8>,
    /// `Some((session, state))`: written only while the newest hook state
    /// of `session` is still `state` (a chat send bound to what it saw).
    pub expect: Option<(String, AgentState)>,
    /// The device that asked for the write. Its scope and managed policy
    /// are checked again at write time.
    pub device: String,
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

/// Writes one job; `false` ends the thread (session gone). The state check,
/// input reservation and PTY write share one `terminal_operations` section
/// (inside `forward_remote_input`) so a hook event cannot change the state
/// between the check and the write.
fn write(shared: &Weak<Shared>, runtime: &Weak<Mutex<Runtime>>, job: Job) -> bool {
    let (Some(shared), Some(runtime)) = (shared.upgrade(), runtime.upgrade()) else {
        return false;
    };
    if shared.remote_relay.policy_blocks_terminal()
        || relock(&shared.remote_relay.store).scope(&job.device) < Scope::Control
    {
        return false;
    }
    let expect = job
        .expect
        .as_ref()
        .map(|(session, state)| (session.as_str(), *state));
    shared
        .forward_remote_input(&runtime, &job.bytes, expect)
        .is_ok()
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
    pub(super) fn writer(&mut self, env: &Env<'_>, session: &str) -> Option<&Writer> {
        if !self.writers.contains_key(session) {
            let runtime = host::live_runtime(env.shared, session)?;
            let writer = Writer::spawn(env.shared, &runtime)?;
            self.writers.insert(session.to_owned(), writer);
        }
        self.writers.get(session)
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
        if term.mode != Mode::Control || term.seq.is_some_and(|last| input.seq <= last) {
            return;
        }
        term.seq = Some(input.seq);
        if !under_rate(&mut term.inputs, env.now_ms) {
            self.audit(env, caller.device, ("refused", "", term_code::LIMIT));
            return;
        }
        term.last_key = Some(std::time::Instant::now());
        let session = stream.session.clone();
        let job = Job {
            bytes: input.bytes,
            expect: None,
            device: caller.device.to_owned(),
        };
        if !self.writer(env, &session).is_some_and(|w| w.send(job)) {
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
