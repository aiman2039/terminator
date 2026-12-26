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
    assert_eq!(relock(&worker.inner.queue).jobs.len(), 0);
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
    assert_eq!(relock(&worker.inner.queue).jobs.len(), 0);
    assert!(!running.cancel.load(Ordering::Acquire));
    let done = worker.take_done();
    assert_eq!(done.len(), 1, "canceled queued job must answer the phone");
    assert_eq!(done[0].peer, [3; 16]);
    assert!(!done[0].response.ok);
    assert!(
        done[0]
            .response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );

    worker.cancel_all();
    assert!(running.cancel.load(Ordering::Acquire));
}

#[test]
fn canceled_running_job_sends_a_failure_response() {
    let worker = Worker::new();
    let running = job(12, [6; 16], "d");
    running.cancel.store(true, Ordering::Release);
    let key = JobKey::of(&running);
    relock(&worker.inner.running).insert(
        key,
        Running {
            device: "d".into(),
            flag: Arc::clone(&running.cancel),
        },
    );
    {
        let mut queue = relock(&worker.inner.queue);
        queue.jobs.push_back(running);
        queue.pending = 1;
    }
    assert!(worker.ensure_threads());
    let deadline = std::time::Instant::now()
        .checked_add(Duration::from_secs(2))
        .unwrap();
    loop {
        let done = worker.take_done();
        if let Some(item) = done.into_iter().next() {
            assert_eq!(item.peer, [6; 16]);
            assert!(!item.response.ok);
            assert!(
                item.response
                    .message
                    .as_deref()
                    .is_some_and(|m| m.contains("canceled"))
            );
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no canceled response");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn cancel_before_a_target_job_arrives_is_remembered() {
    let worker = Worker::new();
    let target = job(13, [7; 16], "d");
    worker.cancel(target.peer, &target.h, target.id);
    let response = worker.execute_sync(target);
    assert!(!response.ok);
    assert!(
        response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );
}

#[test]
fn device_and_all_cancels_reach_late_target_jobs() {
    let worker = Worker::new();
    let mut target = job(14, [8; 16], "d");
    target.cross_generation = true;
    target.now_ms = crate::relay::now_ms().saturating_sub(1_000);
    worker.cancel_device("d");
    let response = worker.execute_sync(target);
    assert!(!response.ok);
    assert!(
        response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );

    let all = Worker::new();
    let mut target = job(15, [9; 16], "e");
    target.cross_generation = true;
    target.now_ms = crate::relay::now_ms().saturating_sub(1_000);
    all.cancel_all();
    let response = all.execute_sync(target);
    assert!(!response.ok);
    assert!(
        response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );
}

#[test]
fn execute_sync_with_a_full_queue_is_limited() {
    let worker = Worker::new();
    relock(&worker.inner.queue).pending = MAX_PENDING;
    let mut target = job(16, [10; 16], "d");
    target.cross_generation = true;
    let response = worker.execute_sync(target);
    assert!(!response.ok);
    assert_eq!(response.error.as_deref(), Some("limit"));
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

#[test]
fn one_device_cannot_take_every_review_slot() {
    let worker = Worker::new();
    for id in 0..u64::try_from(MAX_PENDING_PER_DEVICE).unwrap() {
        let held = job(100 + id, [11; 16], "busy");
        relock(&worker.inner.running).insert(
            JobKey::of(&held),
            Running {
                device: held.device.clone(),
                flag: Arc::clone(&held.cancel),
            },
        );
    }
    let mut more = job(200, [11; 16], "busy");
    more.cross_generation = true;
    assert_eq!(
        worker.execute_sync(more).error.as_deref(),
        Some("limit"),
        "the busy device is at its share"
    );
    assert!(
        !worker.device_full("other"),
        "another device still has room"
    );
}
