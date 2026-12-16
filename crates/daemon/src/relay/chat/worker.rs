//! The relay chat worker thread: about once a second it reads what each
//! open chat's file gained, without holding the job lock while it reads.
//! It ends when no chat is open.
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use terminator_core::agents::conversations::Roots;
use terminator_core::agents::transcript::{Agent, POLL_INTERVAL, Tail, locate};

use super::Inner;
use crate::server::relock;

/// A missing file is searched for again after this long.
const LOCATE_RETRY: Duration = Duration::from_secs(5);

struct Work {
    chat: u32,
    agent: Agent,
    id: String,
    folders: Vec<PathBuf>,
    path: Option<PathBuf>,
    locate: bool,
    tail: Tail,
}

pub(super) fn run(inner: &Inner) {
    loop {
        let work = take_work(inner);
        let Some(work) = work else {
            return;
        };
        let roots = relock(&inner.roots).clone().unwrap_or_else(Roots::discover);
        let done: Vec<_> = work.into_iter().map(|w| read(&roots, w)).collect();
        {
            let mut jobs = relock(&inner.jobs);
            for (chat, path, tail, out) in done {
                if let Some(job) = jobs.get_mut(&chat) {
                    job.path = job.path.take().or(path);
                    job.tail = Some(tail);
                    if out.is_some() {
                        job.out = out;
                    }
                }
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// The tails to read now; `None` (and the worker stops) when no chat is open.
fn take_work(inner: &Inner) -> Option<Vec<Work>> {
    let mut jobs = relock(&inner.jobs);
    if jobs.is_empty() {
        inner.running.store(false, Ordering::Release);
        return None;
    }
    let now = Instant::now();
    let mut work = Vec::new();
    for (chat, job) in jobs.iter_mut() {
        let locate = job.path.is_none()
            && job
                .last_locate
                .is_none_or(|at| now.saturating_duration_since(at) >= LOCATE_RETRY);
        if job.path.is_none() && !locate {
            continue;
        }
        if locate {
            job.last_locate = Some(now);
        }
        let Some(tail) = job.tail.take() else {
            continue;
        };
        work.push(Work {
            chat: *chat,
            agent: job.agent,
            id: job.id.clone(),
            folders: job.folders.clone(),
            path: job.path.clone(),
            locate,
            tail,
        });
    }
    Some(work)
}

type Done = (
    u32,
    Option<PathBuf>,
    Tail,
    Option<(u64, Vec<terminator_core::agents::transcript::Turn>)>,
);

fn read(roots: &Roots, mut work: Work) -> Done {
    let path = match work.path.take() {
        Some(path) => Some(path),
        None if work.locate => locate(roots, work.agent, &work.id, &work.folders),
        None => None,
    };
    let out = path.as_ref().and_then(|file| {
        let changed = work.tail.poll(file, &|| false).ok()?;
        changed.then(|| {
            let transcript = &work.tail.transcript;
            (transcript.first(), transcript.turns().cloned().collect())
        })
    });
    (work.chat, path, work.tail, out)
}
