//! Review worker: blocking Git and CLI reads run off the relay worker thread.
//!
//! Jobs carry a `Weak<Shared>` so a dropped daemon generation can stop its
//! worker threads. Each device has a per-minute limit and a small queue.
//! Access is checked before admission and again when a job starts.
use super::access;
use super::run::{OVERALL_MS, set_cancel};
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

type JobKey = ([u8; 16], u64);
type JobFlag = Arc<AtomicBool>;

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
    running: Mutex<HashMap<JobKey, JobFlag>>,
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
                running: Mutex::new(HashMap::new()),
                stop: AtomicBool::new(false),
            }),
            threads: Mutex::new(Vec::new()),
        }
    }

    /// Checks current access, then queues a review job. Returns a policy
    /// error before touching the rate limit or queue when access is denied.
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
        let key = (job.peer, job.id);
        relock(&self.inner.running).insert(key, Arc::clone(&job.cancel));
        queue.jobs.push_back(job);
        self.inner.cv.notify_one();
        Ok(())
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

    /// Cancels a queued job or marks a running job for cancellation.
    pub(crate) fn cancel(&self, peer: [u8; 16], id: u64) {
        let mut queue = relock(&self.inner.queue);
        let queued = queue
            .jobs
            .iter()
            .position(|job| job.peer == peer && job.id == id);
        if let Some(index) = queued {
            queue.jobs.remove(index);
            queue.pending = queue.pending.saturating_sub(1);
            drop(queue);
            relock(&self.inner.running).remove(&(peer, id));
            return;
        }
        drop(queue);
        if let Some(flag) = relock(&self.inner.running).get(&(peer, id)) {
            flag.store(true, Ordering::Release);
        }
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
        let key = (job.peer, job.id);
        let response = if job.cancel.load(Ordering::Acquire) {
            None
        } else if !job.deadline_ms_is_open() {
            Some(Response::failed(
                job.id,
                error_code::FAILED,
                "Review timed out.",
            ))
        } else {
            Some(execute(&job))
        };
        {
            let mut queue = relock(&inner.queue);
            queue.pending = queue.pending.saturating_sub(1);
        }
        relock(&inner.running).remove(&key);
        if let Some(response) = response
            && !job.cancel.load(Ordering::Acquire)
        {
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
    let options = match access(shared, &job.device) {
        Ok(options) => options,
        Err(code) => {
            let message = if code == term_code::FORBIDDEN {
                "Review is not allowed on the computer."
            } else {
                "The paired device is gone."
            };
            return Response::failed(job.id, code, message);
        }
    };
    let caller = Caller {
        peer: job.peer,
        device: &job.device,
        h: &job.h,
    };
    let env = (
        job.include_text,
        options.terminal,
        job.room.as_str(),
        job.now_ms,
    );
    let previous = set_cancel(Some(Arc::clone(&job.cancel)));
    let reply = gateway::review_op(
        shared,
        caller,
        env,
        (job.id, job.op.clone(), job.deadline_ms),
    );
    set_cancel(previous);
    reply
        .and_then(|reply| reply.response)
        .unwrap_or_else(|| Response::error(job.id, error_code::INVALID))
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
mod tests {
    use super::*;

    fn job(id: u64, peer: [u8; 16], device: &str) -> Job {
        Job {
            shared: Weak::new(),
            peer,
            device: device.into(),
            h: Vec::new(),
            include_text: false,
            room: "room".into(),
            now_ms: 0,
            deadline_ms: 0,
            id,
            op: PhoneOp::ReviewSummary {
                project: "p1".into(),
            },
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn cancel_removes_a_queued_job_and_marks_a_running_one() {
        let worker = Worker::new();
        let queued = job(7, [1; 16], "d");
        let flag = Arc::clone(&queued.cancel);
        {
            let mut queue = relock(&worker.inner.queue);
            queue.jobs.push_back(queued);
            queue.pending = 1;
        }
        relock(&worker.inner.running).insert(([1; 16], 7), Arc::clone(&flag));
        worker.cancel([1; 16], 7);
        assert!(relock(&worker.inner.queue).jobs.is_empty());
        assert_eq!(relock(&worker.inner.queue).pending, 0);
        assert!(!relock(&worker.inner.running).contains_key(&([1; 16], 7)));
        assert!(!flag.load(Ordering::Acquire));

        let running = job(8, [2; 16], "d");
        let running_flag = Arc::clone(&running.cancel);
        relock(&worker.inner.running).insert(([2; 16], 8), Arc::clone(&running_flag));
        worker.cancel([2; 16], 8);
        assert!(running_flag.load(Ordering::Acquire));
    }

    #[test]
    fn dropping_a_worker_detaches_without_joining() {
        let worker = Worker::new();
        assert!(worker.ensure_threads());
        drop(worker);
    }
}
