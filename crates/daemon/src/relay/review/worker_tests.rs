use super::*;

fn job(id: u64, peer: [u8; 16], device: &str) -> Job {
    Job {
        shared: Weak::new(),
        peer,
        device: device.into(),
        h: b"h".to_vec(),
        include_text: false,
        terminal: false,
        cross_generation: false,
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
    let key = JobKey::of(&queued);
    {
        let mut queue = relock(&worker.inner.queue);
        queue.jobs.push_back(queued);
        queue.pending = 1;
    }
    relock(&worker.inner.running).insert(
        key.clone(),
        Running {
            device: "d".into(),
            flag: Arc::clone(&flag),
        },
    );
    worker.cancel([1; 16], b"other", 7);
    assert_eq!(relock(&worker.inner.queue).jobs.len(), 1);
    assert!(!flag.load(Ordering::Acquire));
    worker.cancel([1; 16], b"h", 7);
    assert!(relock(&worker.inner.queue).jobs.is_empty());
    assert_eq!(relock(&worker.inner.queue).pending, 0);
    assert!(!relock(&worker.inner.running).contains_key(&key));

    let running = job(8, [2; 16], "d");
    let key = JobKey::of(&running);
    relock(&worker.inner.running).insert(
        key.clone(),
        Running {
            device: "d".into(),
            flag: Arc::clone(&running.cancel),
        },
    );
    worker.cancel([2; 16], b"h", 8);
    assert!(running.cancel.load(Ordering::Acquire));
}

#[test]
fn cancel_all_and_device_clear_running_and_queued_jobs() {
    let worker = Worker::new();
    let queued = job(9, [3; 16], "a");
    {
        let mut queue = relock(&worker.inner.queue);
        queue.jobs.push_back(queued);
        queue.pending = 1;
    }
    let running = job(10, [4; 16], "b");
    relock(&worker.inner.running).insert(
        JobKey::of(&running),
        Running {
            device: "b".into(),
            flag: Arc::clone(&running.cancel),
        },
    );
    worker.cancel_device("a");
    assert!(relock(&worker.inner.queue).jobs.is_empty());
    assert!(!running.cancel.load(Ordering::Acquire));

    worker.cancel_all();
    assert!(running.cancel.load(Ordering::Acquire));
}

#[test]
fn execute_sync_returns_a_canceled_response_to_its_waiter() {
    let worker = Worker::new();
    let sync = job(11, [5; 16], "d");
    sync.cancel.store(true, Ordering::Release);
    let response = worker.execute_sync(sync);
    assert!(!response.ok);
    assert_eq!(response.error.as_deref(), Some("failed"));
    assert!(
        response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );
}

#[test]
fn dropping_a_worker_detaches_without_joining() {
    let worker = Worker::new();
    assert!(worker.ensure_threads());
    drop(worker);
}
