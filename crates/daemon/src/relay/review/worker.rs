//! Review worker: blocking Git and CLI reads run off the relay worker thread.
//!
//! Jobs carry a `Weak<Shared>` so a dropped daemon generation can stop its
//! worker threads. Each device has a per-minute limit and a small queue.
use super::run::OVERALL_MS;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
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
    pub terminal: bool,
    pub room: String,
    pub now_ms: u64,
    pub deadline_ms: u64,
    pub id: u64,
    pub op: PhoneOp,
}

/// A finished response for one phone session.
pub(crate) struct Done {
    pub peer: [u8; 16],
    /// The Noise handshake hash of the session that sent the request.
    pub h: Vec<u8>,
    pub response: Response,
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

impl Worker {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                queue: Mutex::new(Queue::default()),
                cv: Condvar::new(),
                done: Mutex::new(VecDeque::new()),
                rate: Mutex::new(HashMap::new()),
                stop: AtomicBool::new(false),
            }),
            threads: Mutex::new(Vec::new()),
        }
    }

    /// Queues a review job. Returns `limit` when the rate or queue is full.
    pub(crate) fn submit(&self, job: Job, now_ms: u64) -> Result<(), &'static str> {
        {
            let mut rate = relock(&self.inner.rate);
            let entry = rate.entry(job.device.clone()).or_default();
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
        }
        if !self.ensure_threads() {
            return Err(term_code::LIMIT);
        }
        let mut queue = relock(&self.inner.queue);
        if queue.pending >= MAX_PENDING {
            return Err(term_code::LIMIT);
        }
        queue.pending = queue.pending.saturating_add(1);
        queue.jobs.push_back(job);
        self.inner.cv.notify_one();
        Ok(())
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
        self.inner.stop.store(true, Ordering::Release);
        self.inner.cv.notify_all();
        let threads: Vec<JoinHandle<()>> = {
            let mut guard = relock(&self.threads);
            guard.drain(..).collect()
        };
        for thread in threads {
            let _ = thread.join();
        }
    }
}

fn worker_loop(inner: Arc<Inner>) {
    loop {
        let job = next_job(&inner);
        let Some(job) = job else { return };
        let response = if !job.deadline_ms_is_open() {
            Response::failed(job.id, error_code::FAILED, "Review timed out.")
        } else {
            execute(&job)
        };
        {
            let mut queue = relock(&inner.queue);
            queue.pending = queue.pending.saturating_sub(1);
        }
        relock(&inner.done).push_back(Done {
            peer: job.peer,
            h: job.h.clone(),
            response,
        });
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

fn execute(job: &Job) -> Response {
    let Some(shared) = job.shared.upgrade() else {
        return Response::failed(job.id, error_code::FAILED, "The computer is shutting down.");
    };
    let caller = Caller {
        peer: job.peer,
        device: &job.device,
        h: &job.h,
    };
    let env = (
        job.include_text,
        job.terminal,
        job.room.as_str(),
        job.now_ms,
    );
    gateway::review_op(
        &shared,
        caller,
        env,
        (job.id, job.op.clone(), job.deadline_ms),
    )
    .and_then(|reply| reply.response)
    .unwrap_or_else(|| Response::error(job.id, error_code::INVALID))
}

/// The deadline for one review job submitted at `now_ms`.
pub(crate) fn deadline_from(now_ms: u64) -> u64 {
    now_ms.saturating_add(OVERALL_MS)
}
