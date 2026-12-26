//! Review worker: blocking Git and CLI reads run off the relay worker thread.
//!
//! Jobs carry a `Weak<Shared>` so a dropped daemon generation can stop its
//! worker threads. Each device has a per-minute limit and a small queue.
//! Access is checked before admission and again when a job starts.
use super::access;
use super::run::{OVERALL_MS, set_cancel};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use terminator_relay_proto::app::{PhoneOp, Response, error_code};
use terminator_relay_proto::term::error_code as term_code;

use crate::relay::gateway;
use crate::relay::terminal::Caller;
use crate::server::{Shared, relock};

#[path = "worker_cancel.rs"]
mod cancel;

/// Accepted review operations per device per minute.
pub(crate) const REVIEWS_PER_MINUTE: usize = 60;
/// Queued and running review jobs per daemon.
pub(crate) const MAX_PENDING: usize = 8;
/// Queued and running review jobs per device, so one phone cannot take
/// every daemon slot.
pub(crate) const MAX_PENDING_PER_DEVICE: usize = 4;
const WINDOW_MS: u64 = 60_000;
const THREADS: usize = 2;
/// A cancel for a target job that has not arrived yet stays for this long.
const CANCEL_TOMBSTONE_MS: u64 = 30_000;
const MAX_TOMBSTONES: usize = 256;

/// One review request captured from the relay engine.
pub(crate) struct Job {
    pub shared: Weak<Shared>,
    pub peer: [u8; 16],
    pub device: String,
    pub h: Vec<u8>,
    pub include_text: bool,
    /// Current switch at dispatch, used only for cross-generation jobs.
    pub terminal: bool,
    /// True when a draining generation runs this job for the active one.
    pub cross_generation: bool,
    pub room: String,
    pub now_ms: u64,
    pub deadline_ms: u64,
    pub id: u64,
    pub op: PhoneOp,
    pub cancel: Arc<AtomicBool>,
}

/// A finished response for one phone session.
pub(crate) struct Done {
    pub peer: [u8; 16],
    /// The Noise handshake hash of the session that sent the request.
    pub h: Vec<u8>,
    pub response: Response,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct JobKey {
    peer: [u8; 16],
    h: Vec<u8>,
    id: u64,
}

impl JobKey {
    fn of(job: &Job) -> Self {
        Self {
            peer: job.peer,
            h: job.h.clone(),
            id: job.id,
        }
    }
}

struct Running {
    device: String,
    flag: Arc<AtomicBool>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    pending: usize,
}

/// Requests already canceled before they reach this generation.
#[derive(Default)]
struct CancelCutoffs {
    all: Option<u64>,
    devices: HashMap<String, u64>,
}

/// One Noise session's review Face ID counter.
#[derive(Clone, PartialEq, Eq, Hash)]
struct AuthSession {
    peer: [u8; 16],
    h: Vec<u8>,
}

const MAX_AUTH_SESSIONS: usize = 64;

struct Inner {
    queue: Mutex<Queue>,
    cv: Condvar,
    done: Mutex<VecDeque<Done>>,
    rate: Mutex<HashMap<String, VecDeque<u64>>>,
    running: Mutex<HashMap<JobKey, Running>>,
    waiters: Mutex<HashMap<JobKey, mpsc::SyncSender<Response>>>,
    canceled_keys: Mutex<HashMap<JobKey, u64>>,
    cutoffs: Mutex<CancelCutoffs>,
    auth_ctrs: Mutex<HashMap<AuthSession, u64>>,
    stop: AtomicBool,
}

/// Owns the review worker threads of one daemon generation.
pub(crate) struct Worker {
    inner: Arc<Inner>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Default for Worker {
    fn default() -> Self {
        Self::new()
    }
}

fn canceled(id: u64) -> Response {
    Response::failed(id, error_code::FAILED, "Review canceled.")
}

impl Worker {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                queue: Mutex::new(Queue::default()),
                cv: Condvar::new(),
                done: Mutex::new(VecDeque::new()),
                rate: Mutex::new(HashMap::new()),
                running: Mutex::new(HashMap::new()),
                waiters: Mutex::new(HashMap::new()),
                canceled_keys: Mutex::new(HashMap::new()),
                cutoffs: Mutex::new(CancelCutoffs::default()),
                auth_ctrs: Mutex::new(HashMap::new()),
                stop: AtomicBool::new(false),
            }),
            threads: Mutex::new(Vec::new()),
        }
    }

    /// Checks current access, then queues a review job. Refusals happen
    /// before the rate limit and queue.
    pub(crate) fn submit(&self, job: Job, now_ms: u64) -> Result<(), &'static str> {
        let Some(shared) = job.shared.upgrade() else {
            return Err(error_code::NOT_FOUND);
        };
        if let Err(code) = access(&shared, &job.device) {
            super::record_refusal(&shared, &job.device, code);
            return Err(code);
        }
        let request = super::AuthCheck {
            device: &job.device,
            room: &job.room,
            h: &job.h,
            op: &job.op,
        };
        let session = AuthSession {
            peer: job.peer,
            h: job.h.clone(),
        };
        let mut ctrs = relock(&self.inner.auth_ctrs);
        let last = ctrs.get(&session).copied();
        match super::check_auth(&shared, &request, last) {
            Ok(Some(open_ctr)) => {
                if !ctrs.contains_key(&session)
                    && ctrs.len() >= MAX_AUTH_SESSIONS
                    && let Some(oldest) = ctrs.keys().next().cloned()
                {
                    ctrs.remove(&oldest);
                }
                ctrs.insert(session, open_ctr);
            }
            Ok(None) => {}
            Err(code) => {
                drop(ctrs);
                super::record_refusal(&shared, &job.device, code);
                return Err(code);
            }
        }
        drop(ctrs);
        if self.is_canceled(&job) {
            relock(&self.inner.done).push_back(Done {
                peer: job.peer,
                h: job.h.clone(),
                response: canceled(job.id),
            });
            return Ok(());
        }
        if let Err(code) = self.record_rate(&job.device, now_ms) {
            super::record_refusal(&shared, &job.device, code);
            return Err(code);
        }
        if !self.ensure_threads() {
            super::record_refusal(&shared, &job.device, term_code::LIMIT);
            return Err(term_code::LIMIT);
        }
        let mut queue = relock(&self.inner.queue);
        if queue.pending >= MAX_PENDING || self.device_full(&job.device) {
            drop(queue);
            super::record_refusal(&shared, &job.device, term_code::LIMIT);
            return Err(term_code::LIMIT);
        }
        queue.pending = queue.pending.saturating_add(1);
        let key = JobKey::of(&job);
        relock(&self.inner.running).insert(
            key,
            Running {
                device: job.device.clone(),
                flag: Arc::clone(&job.cancel),
            },
        );
        queue.jobs.push_back(job);
        self.inner.cv.notify_one();
        Ok(())
    }

    /// Runs one job on this generation's worker and waits for its response.
    /// Used when another generation calls the owner over IPC.
    pub(crate) fn execute_sync(&self, job: Job) -> Response {
        let id = job.id;
        if self.is_canceled(&job) {
            return canceled(id);
        }
        if !self.ensure_threads() {
            Self::audit_refusal(&job, term_code::LIMIT);
            return Response::error(id, term_code::LIMIT);
        }
        let key = JobKey::of(&job);
        let flag = Arc::clone(&job.cancel);
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut queue = relock(&self.inner.queue);
            if queue.pending >= MAX_PENDING || self.device_full(&job.device) {
                drop(queue);
                Self::audit_refusal(&job, term_code::LIMIT);
                return Response::error(id, term_code::LIMIT);
            }
            queue.pending = queue.pending.saturating_add(1);
            relock(&self.inner.running).insert(
                key.clone(),
                Running {
                    device: job.device.clone(),
                    flag: Arc::clone(&flag),
                },
            );
            relock(&self.inner.waiters).insert(key.clone(), tx);
            queue.jobs.push_back(job);
            self.inner.cv.notify_one();
        }
        let wait = Duration::from_millis(OVERALL_MS.saturating_add(2_000));
        if let Ok(response) = rx.recv_timeout(wait) {
            return response;
        }
        flag.store(true, Ordering::Release);
        relock(&self.inner.waiters).remove(&key);
        Response::failed(id, error_code::FAILED, "Review timed out.")
    }

    fn record_rate(&self, device: &str, now_ms: u64) -> Result<(), &'static str> {
        let mut rate = relock(&self.inner.rate);
        let entry = rate.entry(device.to_owned()).or_default();
        while let Some(first) = entry.front().copied() {
            if first.saturating_add(WINDOW_MS) <= now_ms {
                entry.pop_front();
            } else {
                break;
            }
        }
        if entry.len() >= REVIEWS_PER_MINUTE {
            return Err(term_code::LIMIT);
        }
        entry.push_back(now_ms);
        Ok(())
    }

    /// True when `device` already has its share of queued and running jobs.
    /// Lock order: called under `queue`, takes `running`.
    fn device_full(&self, device: &str) -> bool {
        relock(&self.inner.running)
            .values()
            .filter(|r| r.device == device)
            .count()
            >= MAX_PENDING_PER_DEVICE
    }

    /// True while a job runs or a finished response waits to be sent.
    pub(crate) fn busy(&self) -> bool {
        relock(&self.inner.queue).pending > 0 || !relock(&self.inner.done).is_empty()
    }

    /// Takes every finished response in completion order.
    pub(crate) fn take_done(&self) -> Vec<Done> {
        let mut done = relock(&self.inner.done);
        done.drain(..).collect()
    }

    fn ensure_threads(&self) -> bool {
        let mut threads = relock(&self.threads);
        if !threads.is_empty() {
            return true;
        }
        for index in 0..THREADS {
            let inner = Arc::clone(&self.inner);
            let name = format!("review-{index}");
            if let Ok(handle) = thread::Builder::new()
                .name(name)
                .spawn(move || worker_loop(inner))
            {
                threads.push(handle);
            }
        }
        !threads.is_empty()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Detach, never join: Drop can run on a worker thread when the last
        // Arc<Shared> drops inside a job. Threads stop on the flag.
        self.inner.stop.store(true, Ordering::Release);
        self.inner.cv.notify_all();
        let threads: Vec<JoinHandle<()>> = {
            let mut guard = relock(&self.threads);
            guard.drain(..).collect()
        };
        drop(threads);
    }
}

fn worker_loop(inner: Arc<Inner>) {
    loop {
        let job = next_job(&inner);
        let Some(job) = job else { return };
        let key = JobKey::of(&job);
        let mut response = if job.cancel.load(Ordering::Acquire) {
            canceled(job.id)
        } else if !job.deadline_ms_is_open() {
            Response::failed(job.id, error_code::FAILED, "Review timed out.")
        } else {
            execute(&job)
        };
        if job.cancel.load(Ordering::Acquire) {
            response = canceled(job.id);
        }
        {
            let mut queue = relock(&inner.queue);
            queue.pending = queue.pending.saturating_sub(1);
        }
        relock(&inner.running).remove(&key);
        let waiter = relock(&inner.waiters).remove(&key);
        if let Some(tx) = waiter {
            let _ = tx.send(response);
        } else if !job.cross_generation {
            relock(&inner.done).push_back(Done {
                peer: job.peer,
                h: job.h.clone(),
                response,
            });
        }
    }
}

impl Job {
    fn deadline_ms_is_open(&self) -> bool {
        self.deadline_ms == 0 || crate::relay::now_ms() < self.deadline_ms
    }
}

fn next_job(inner: &Inner) -> Option<Job> {
    let mut queue = relock(&inner.queue);
    loop {
        if inner.stop.load(Ordering::Acquire) {
            return None;
        }
        if let Some(job) = queue.jobs.pop_front() {
            return Some(job);
        }
        queue = inner
            .cv
            .wait(queue)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

fn access_denied(id: u64, code: &'static str) -> Response {
    let message = if code == term_code::FORBIDDEN {
        "Review is not allowed on the computer."
    } else {
        "The paired device is gone."
    };
    Response::failed(id, code, message)
}

/// Runs one job against the current switch and scope. The current options
/// replace the snapshot taken when the request arrived.
pub(crate) fn execute_for(shared: &Arc<Shared>, job: &Job) -> Response {
    let (terminal, include_text) = if job.cross_generation {
        if let Err(code) = super::access_scope(shared, &job.device) {
            super::record_refusal(shared, &job.device, code);
            return access_denied(job.id, code);
        }
        (job.terminal, job.include_text)
    } else {
        match access(shared, &job.device) {
            Ok(options) => (options.terminal, job.include_text),
            Err(code) => {
                super::record_refusal(shared, &job.device, code);
                return access_denied(job.id, code);
            }
        }
    };
    let caller = Caller {
        peer: job.peer,
        device: &job.device,
        h: &job.h,
    };
    let previous = set_cancel(Some(Arc::clone(&job.cancel)));
    let response = if job.cross_generation {
        let env = crate::relay::terminal::Env {
            shared,
            service: &shared.remote_relay,
            enabled: terminal,
            include_text,
            room: &job.room,
            now_ms: job.now_ms,
            deadline_ms: job.deadline_ms,
        };
        crate::relay::terminal::review_handle(&env, caller, (job.id, job.op.clone()))
    } else {
        let env = (include_text, terminal, job.room.as_str(), job.now_ms);
        gateway::review_op(
            shared,
            caller,
            env,
            (job.id, job.op.clone(), job.deadline_ms),
        )
        .and_then(|reply| {
            gateway::preserve_out(shared, reply.out);
            reply.response
        })
        .unwrap_or_else(|| Response::error(job.id, error_code::INVALID))
    };
    set_cancel(previous);
    response
}

fn execute(job: &Job) -> Response {
    let Some(shared) = job.shared.upgrade() else {
        return Response::failed(job.id, error_code::FAILED, "The computer is shutting down.");
    };
    execute_for(&shared, job)
}

/// The deadline for one review job submitted at `now_ms`.
pub(crate) fn deadline_from(now_ms: u64) -> u64 {
    now_ms.saturating_add(OVERALL_MS)
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
