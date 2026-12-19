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

/// Accepted review operations per device per minute.
pub(crate) const REVIEWS_PER_MINUTE: usize = 60;
/// Queued and running review jobs per daemon.
pub(crate) const MAX_PENDING: usize = 8;
const WINDOW_MS: u64 = 60_000;
const THREADS: usize = 2;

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

struct Inner {
    queue: Mutex<Queue>,
    cv: Condvar,
    done: Mutex<VecDeque<Done>>,
    rate: Mutex<HashMap<String, VecDeque<u64>>>,
    running: Mutex<HashMap<JobKey, Running>>,
    waiters: Mutex<HashMap<JobKey, mpsc::SyncSender<Response>>>,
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
                stop: AtomicBool::new(false),
            }),
            threads: Mutex::new(Vec::new()),
        }
    }

    /// Checks current access, then queues a review job. Refusals happen
    /// before the rate limit and queue.
    pub(crate) fn submit(&self, job: Job, now_ms: u64) -> Result<(), &'static str> {
        {
            let Some(shared) = job.shared.upgrade() else {
                return Err(error_code::NOT_FOUND);
            };
            access(&shared, &job.device)?;
        }
        self.record_rate(&job.device, now_ms)?;
        if !self.ensure_threads() {
            return Err(term_code::LIMIT);
        }
        let mut queue = relock(&self.inner.queue);
        if queue.pending >= MAX_PENDING {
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
        if !self.ensure_threads() {
            return Response::error(job.id, term_code::LIMIT);
        }
        let id = job.id;
        let key = JobKey::of(&job);
        let flag = Arc::clone(&job.cancel);
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut queue = relock(&self.inner.queue);
            if queue.pending >= MAX_PENDING {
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

    /// Cancels one request in one Noise session.
    pub(crate) fn cancel(&self, peer: [u8; 16], h: &[u8], id: u64) {
        let key = JobKey {
            peer,
            h: h.to_vec(),
            id,
        };
        let mut queue = relock(&self.inner.queue);
        let queued = queue.jobs.iter().position(|job| JobKey::of(job) == key);
        if let Some(index) = queued {
            let Some(job) = queue.jobs.remove(index) else {
                return;
            };
            queue.pending = queue.pending.saturating_sub(1);
            drop(queue);
            relock(&self.inner.running).remove(&key);
            if let Some(tx) = relock(&self.inner.waiters).remove(&key) {
                let _ = tx.send(canceled(job.id));
            }
            return;
        }
        drop(queue);
        if let Some(running) = relock(&self.inner.running).get(&key) {
            running.flag.store(true, Ordering::Release);
        }
    }

    fn cancel_where(&self, should_cancel: impl Fn(&str) -> bool) -> bool {
        let removed: Vec<Job> = {
            let mut queue = relock(&self.inner.queue);
            let mut kept = VecDeque::new();
            let mut removed = Vec::new();
            while let Some(job) = queue.jobs.pop_front() {
                if should_cancel(&job.device) {
                    removed.push(job);
                } else {
                    kept.push_back(job);
                }
            }
            queue.jobs = kept;
            queue.pending = queue.pending.saturating_sub(removed.len());
            removed
        };
        let mut changed = !removed.is_empty();
        {
            let mut running = relock(&self.inner.running);
            for job in &removed {
                if let Some(entry) = running.remove(&JobKey::of(job)) {
                    entry.flag.store(true, Ordering::Release);
                }
            }
            for entry in running.values() {
                if should_cancel(&entry.device) && !entry.flag.swap(true, Ordering::AcqRel) {
                    changed = true;
                }
            }
        }
        let mut waiters = relock(&self.inner.waiters);
        for job in removed {
            if let Some(tx) = waiters.remove(&JobKey::of(&job)) {
                let _ = tx.send(canceled(job.id));
            }
        }
        changed
    }

    /// Cancels every queued and running review job. True when anything
    /// changed from live to canceled.
    pub(crate) fn cancel_all(&self) -> bool {
        self.cancel_where(|_| true)
    }

    /// Cancels queued and running jobs of one device.
    pub(crate) fn cancel_device(&self, device: &str) -> bool {
        self.cancel_where(|job_device| job_device == device)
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
        let response = if job.cancel.load(Ordering::Acquire) {
            canceled(job.id)
        } else if !job.deadline_ms_is_open() {
            Response::failed(job.id, error_code::FAILED, "Review timed out.")
        } else {
            execute(&job)
        };
        {
            let mut queue = relock(&inner.queue);
            queue.pending = queue.pending.saturating_sub(1);
        }
        relock(&inner.running).remove(&key);
        let waiter = relock(&inner.waiters).remove(&key);
        if let Some(tx) = waiter {
            let _ = tx.send(response);
        } else if !job.cancel.load(Ordering::Acquire) {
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

/// Runs one job against the current switch and scope. The current options
/// replace the snapshot taken when the request arrived.
pub(crate) fn execute_for(shared: &Arc<Shared>, job: &Job) -> Response {
    let (terminal, include_text) = if job.cross_generation {
        if let Err(code) = super::access_scope(shared, &job.device) {
            super::record_refusal(shared, &job.device, code);
            return Response::failed(job.id, code, "The paired device is gone.");
        }
        (job.terminal, job.include_text)
    } else {
        match access(shared, &job.device) {
            Ok(options) => (options.terminal, job.include_text),
            Err(code) => {
                super::record_refusal(shared, &job.device, code);
                let message = if code == term_code::FORBIDDEN {
                    "Review is not allowed on the computer."
                } else {
                    "The paired device is gone."
                };
                return Response::failed(job.id, code, message);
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
            room: &job.room,
            now_ms: job.now_ms,
            deadline_ms: job.deadline_ms,
        };
        let response =
            relock(&shared.remote_relay.hub).handle(&env, caller, (job.id, job.op.clone()));
        response.unwrap_or_else(|| Response::error(job.id, error_code::INVALID))
    } else {
        let env = (include_text, terminal, job.room.as_str(), job.now_ms);
        gateway::review_op(
            shared,
            caller,
            env,
            (job.id, job.op.clone(), job.deadline_ms),
        )
        .and_then(|reply| reply.response)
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
