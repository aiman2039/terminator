use super::*;

impl Worker {
    pub(super) fn audit_refusal(job: &Job, code: &'static str) {
        if let Some(shared) = job.shared.upgrade() {
            super::super::record_refusal(&shared, &job.device, code);
        }
    }

    fn take_tombstone(&self, key: &JobKey) -> bool {
        relock(&self.inner.canceled_keys).remove(key).is_some()
    }

    fn tombstone(&self, key: JobKey) {
        let now = crate::relay::now_ms();
        let mut keys = relock(&self.inner.canceled_keys);
        keys.retain(|_, at| *at > now);
        if keys.len() >= MAX_TOMBSTONES
            && let Some(oldest) = keys
                .iter()
                .min_by_key(|(_, at)| **at)
                .map(|(k, _)| k.clone())
        {
            keys.remove(&oldest);
        }
        keys.insert(key, now.saturating_add(CANCEL_TOMBSTONE_MS));
    }

    pub(super) fn is_canceled(&self, job: &Job) -> bool {
        if self.take_tombstone(&JobKey::of(job)) {
            return true;
        }
        let cutoffs = relock(&self.inner.cutoffs);
        cutoffs.all.is_some_and(|at| job.now_ms <= at)
            || cutoffs
                .devices
                .get(&job.device)
                .is_some_and(|at| job.now_ms <= *at)
    }

    fn set_cutoff(&self, device: Option<&str>) {
        let now = crate::relay::now_ms();
        let mut cutoffs = relock(&self.inner.cutoffs);
        if let Some(device) = device {
            let entry = cutoffs.devices.entry(device.to_owned()).or_default();
            *entry = (*entry).max(now);
        } else {
            cutoffs.all = Some(cutoffs.all.map_or(now, |at| at.max(now)));
        }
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
            self.deliver_canceled(job);
            return;
        }
        drop(queue);
        let running = relock(&self.inner.running);
        if let Some(entry) = running.get(&key) {
            entry.flag.store(true, Ordering::Release);
            return;
        }
        drop(running);
        self.tombstone(key);
    }

    /// Sends a canceled response to the waiting IPC caller, or to the
    /// phone when this generation owns the request.
    fn deliver_canceled(&self, job: Job) {
        let key = JobKey::of(&job);
        if let Some(tx) = relock(&self.inner.waiters).remove(&key) {
            let _ = tx.send(canceled(job.id));
            return;
        }
        if !job.cross_generation {
            relock(&self.inner.done).push_back(Done {
                peer: job.peer,
                h: job.h,
                response: canceled(job.id),
            });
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
        for job in removed {
            self.deliver_canceled(job);
        }
        changed
    }

    /// Cancels every queued and running review job. True when anything
    /// changed from live to canceled.
    pub(crate) fn cancel_all(&self) -> bool {
        self.set_cutoff(None);
        self.cancel_where(|_| true)
    }

    /// Cancels queued and running jobs of one device.
    pub(crate) fn cancel_device(&self, device: &str) -> bool {
        self.set_cutoff(Some(device));
        self.cancel_where(|job_device| job_device == device)
    }
}
