use anyhow::{Context, Result, anyhow, ensure};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use terminator_core::*;

use super::super::shared::{HistoryJob, Runtime, Shared, relock};
use super::archived::ArchivedOwner;
use crate::storage;

/// Why a phone reply could not be typed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoticeReplyError {
    NotFound,
    Stale,
    /// The terminal write failed.
    Input,
}

impl Shared {
    /// Reserves one input write: the caller holds `terminal_operations`
    /// and this assigns the ordering tick and counts the write in flight.
    /// The PTY write itself runs outside the lock so a full buffer never
    /// stalls hook events or permission answers.
    fn reserve_input_locked(
        &self,
        runtime: &Arc<Mutex<Runtime>>,
    ) -> Result<Arc<Mutex<Box<dyn Write + Send>>>> {
        let tick = relock(&self.remote_relay.gate).next_tick();
        let mut rt = relock(runtime);
        ensure!(!rt.ended && !rt.closing, "Session is closing");
        rt.last_input = tick;
        rt.inputs_in_flight = rt.inputs_in_flight.saturating_add(1);
        Ok(Arc::clone(&rt.writer))
    }

    /// Client input (GUI, ctl, phone reply, broadcast): the one entry point.
    /// It marks the session so a phone permission answer that the hook
    /// event preceded is refused.
    pub(crate) fn forward_input(&self, runtime: &Arc<Mutex<Runtime>>, bytes: &[u8]) -> Result<()> {
        let writer = {
            let _operation = relock(&self.terminal_operations);
            self.reserve_input_locked(runtime)?
        };
        self.write_reserved(runtime, &writer, bytes)
    }

    /// A phone or relay input job. Holds `terminal_operations` across the
    /// optional agent-state check and the input reservation, so a hook
    /// event cannot move the state after the check and before the input is
    /// ordered. Returns `Ok(false)` when the expected state no longer holds
    /// (nothing was typed). Never calls `forward_input`, which would re-lock.
    pub(crate) fn forward_remote_input(
        &self,
        runtime: &Arc<Mutex<Runtime>>,
        bytes: &[u8],
        expect: Option<(&str, AgentState)>,
    ) -> Result<bool> {
        let writer = {
            let _operation = relock(&self.terminal_operations);
            if let Some((session, expected)) = expect {
                let current = relock(&self.state)
                    .agents
                    .iter()
                    .filter(|agent| agent.session_id == session)
                    .max_by_key(|agent| agent.updated)
                    .map(|agent| agent.state);
                if current != Some(expected) {
                    return Ok(false);
                }
            }
            self.reserve_input_locked(runtime)?
        };
        self.write_reserved(runtime, &writer, bytes).map(|()| true)
    }

    /// A queued relay reply to notice `notice` on `session`: holds
    /// `terminal_operations` across the notice state check and the input
    /// reservation, so a hook event cannot change the state between them.
    #[expect(
        clippy::too_many_arguments,
        reason = "queued reply carries runtime, session, notice, seen state and bytes"
    )]
    pub(crate) fn forward_remote_reply(
        &self,
        runtime: &Arc<Mutex<Runtime>>,
        session: &str,
        notice: &str,
        seen: AgentState,
        bytes: &[u8],
    ) -> std::result::Result<bool, NoticeReplyError> {
        let writer = {
            let _operation = relock(&self.terminal_operations);
            let target =
                crate::remote_reply::api::reply_session(&relock(&self.state), notice, seen)
                    .map_err(|refusal| match refusal {
                        crate::remote_reply::api::Refusal::NotFound => NoticeReplyError::NotFound,
                        crate::remote_reply::api::Refusal::Stale => NoticeReplyError::Stale,
                    })?;
            if target != session {
                return Err(NoticeReplyError::Stale);
            }
            self.reserve_input_locked(runtime)
                .map_err(|_| NoticeReplyError::Input)?
        };
        self.write_reserved(runtime, &writer, bytes)
            .map(|()| true)
            .map_err(|_| NoticeReplyError::Input)
    }

    /// A notice reply: one `terminal_operations` critical section for the
    /// notice state check and the input reservation, so a hook event cannot
    /// change the state between the check and the input.
    pub(crate) fn reply_to_notice(
        &self,
        notice: &str,
        seen: AgentState,
        text: &str,
    ) -> std::result::Result<(), NoticeReplyError> {
        let (runtime, writer) = {
            let _operation = relock(&self.terminal_operations);
            let session =
                crate::remote_reply::api::reply_session(&relock(&self.state), notice, seen)
                    .map_err(|refusal| match refusal {
                        crate::remote_reply::api::Refusal::NotFound => NoticeReplyError::NotFound,
                        crate::remote_reply::api::Refusal::Stale => NoticeReplyError::Stale,
                    })?;
            let runtime = self
                .runtime(&session)
                .map_err(|_| NoticeReplyError::Stale)?;
            let writer = self
                .reserve_input_locked(&runtime)
                .map_err(|_| NoticeReplyError::Input)?;
            (runtime, writer)
        };
        self.write_reserved(&runtime, &writer, text.as_bytes())
            .map_err(|_| NoticeReplyError::Input)
    }

    /// Terminal query replies (DA/DSR/OSC) the daemon writes for the
    /// program: not client input, so they leave the input mark alone.
    pub(crate) fn forward_terminal_reply(
        &self,
        runtime: &Arc<Mutex<Runtime>>,
        bytes: &[u8],
    ) -> Result<()> {
        let writer = {
            let _operation = relock(&self.terminal_operations);
            let mut runtime = relock(runtime);
            ensure!(!runtime.ended && !runtime.closing, "Session is closing");
            runtime.inputs_in_flight = runtime.inputs_in_flight.saturating_add(1);
            Arc::clone(&runtime.writer)
        };
        self.write_reserved(runtime, &writer, bytes)
    }

    /// Writes for a caller that already counted itself in
    /// `inputs_in_flight`, then ends that count.
    pub(crate) fn write_reserved(
        &self,
        runtime: &Arc<Mutex<Runtime>>,
        writer: &Arc<Mutex<Box<dyn Write + Send>>>,
        bytes: &[u8],
    ) -> Result<()> {
        // A full PTY input buffer must not block other panes or Stop.
        // In-flight input makes idle-close ineligible until it finishes.
        let result = {
            let mut writer = relock(writer);
            writer.write_all(bytes).and_then(|()| writer.flush())
        };
        {
            let _operation = relock(&self.terminal_operations);
            let mut runtime = relock(runtime);
            runtime.inputs_in_flight = runtime.inputs_in_flight.saturating_sub(1);
        }
        result.map_err(Into::into)
    }

    pub(crate) fn prune_global(self: &Arc<Self>, owners: &[generations::Generation]) -> Result<()> {
        let mut segments = Vec::new();
        let mut budgets = HashMap::<String, u64>::new();
        for owner in owners
            .iter()
            .filter(|g| g.status != generations::Status::Prepared)
        {
            budgets.insert(owner.id.clone(), 0);
            for path in storage::history_files(&owner.paths(), None) {
                // The history worker may delete a segment after the listing.
                let metadata = match fs::metadata(&path) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    metadata => metadata?,
                };
                let usage = budgets
                    .get_mut(&owner.id)
                    .ok_or_else(|| anyhow!("Missing history budget"))?;
                *usage = usage
                    .checked_add(metadata.len())
                    .ok_or_else(|| anyhow!("History budget overflow"))?;
                segments.push((metadata.modified()?, owner.id.clone(), metadata.len()));
            }
        }
        segments.sort_by_key(|s| s.0);
        let total_mib = relock(&self.state).settings.total_mib;
        let limit = total_mib
            .checked_mul(1024)
            .and_then(|value| value.checked_mul(1024))
            .ok_or_else(|| anyhow!("History budget overflow"))?;
        let original_budgets = budgets.clone();
        let mut total: u64 = budgets.values().sum();
        for (_, owner, bytes) in segments {
            if total <= limit {
                break;
            }
            total = total.saturating_sub(bytes);
            let budget = budgets
                .get_mut(&owner)
                .ok_or_else(|| anyhow!("Missing history budget"))?;
            *budget = budget
                .checked_sub(bytes)
                .ok_or_else(|| anyhow!("History budget underflow"))?;
        }
        let mine = relock(&self.state).generation.clone();
        for owner in owners
            .iter()
            .filter(|g| g.status != generations::Status::Prepared)
        {
            let budget = budgets
                .get(&owner.id)
                .copied()
                .ok_or_else(|| anyhow!("Missing history budget"))?;
            let original = original_budgets
                .get(&owner.id)
                .copied()
                .ok_or_else(|| anyhow!("Missing history budget"))?;
            let reduced = budget < original;
            if !reduced && owner.status != generations::Status::Retired {
                continue;
            }
            let request = Request::PruneHistory {
                budget: if reduced { budget } else { limit },
            };
            self.prune_owner_history(owner, request, &mine)?;
        }
        Ok(())
    }

    pub(crate) fn prune_owner_history(
        self: &Arc<Self>,
        owner: &generations::Generation,
        request: Request,
        mine: &str,
    ) -> Result<()> {
        if owner.status != generations::Status::Retired || owner.id == mine {
            if owner.id == mine {
                self.handle(request)?;
            } else {
                rpc(&owner.paths(), request)?;
            }
            return Ok(());
        }
        if generations::saved(&owner.paths())?
            .sessions
            .iter()
            .any(|s| s.lifecycle.live())
        {
            return Ok(());
        }
        self.handle(Request::Archived {
            generation: owner.id.clone(),
            request: Box::new(request),
        })?;
        Ok(())
    }

    pub(crate) fn handle_archived(
        self: &Arc<Self>,
        generation: String,
        request: Box<Request>,
    ) -> Result<Response> {
        let root = self
            .catalog_paths
            .as_ref()
            .context("No generation catalog")?;
        // Same bounded wait as the live request path: fail fast and
        // retryable instead of hanging past the client's deadline.
        let _coordination = generations::coordinate_timeout(root, Duration::from_secs(2))?;
        let catalog = generations::Catalog::open(root)?;
        if catalog.active()?.as_deref() == Some(generation.as_str()) {
            drop(_coordination);
            return self.handle(*request);
        }
        let owner = catalog
            .generations()?
            .into_iter()
            .find(|g| g.id == generation && g.status == generations::Status::Retired)
            .context("Owner is not retired")?;
        let paths = owner.paths();
        let (store, mut state) = storage::Store::open(&paths)?;
        ensure!(
            !state.sessions.iter().any(|s| s.lifecycle.live()),
            "Retired owner still has live records"
        );
        let mut archived = ArchivedOwner {
            paths: &paths,
            root,
            state: &mut state,
        };
        if let Some(response) = archived.apply(*request)? {
            return Ok(response);
        }
        state.revision = state.revision.saturating_add(1);
        store.save(&state)?;
        Ok(Response::Ok)
    }

    pub(crate) fn history_clear(&self, session: Option<String>, remove: bool) -> Result<()> {
        self.history_request(|tx| HistoryJob::Clear(session, remove, tx))
    }

    /// Ask the history worker and wait for its answer, 3 s in all. The
    /// queue is bounded: while heavy output keeps it full, the request
    /// waits for room only until the same deadline, so a slow disk never
    /// holds a request (and its client slot) past the client's timeout.
    pub(crate) fn history_request<T>(
        &self,
        job: impl FnOnce(mpsc::Sender<Result<T, String>>) -> HistoryJob,
    ) -> Result<T> {
        let deadline = std::time::Instant::now()
            .checked_add(Duration::from_secs(3))
            .context("History deadline overflow")?;
        let (tx, rx) = mpsc::channel();
        let mut job = job(tx);
        loop {
            match self.history.try_send(job) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Full(back)) => {
                    ensure!(
                        std::time::Instant::now() < deadline,
                        "History storage is busy"
                    );
                    job = back;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    anyhow::bail!("History storage worker stopped")
                }
            }
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        rx.recv_timeout(left)?.map_err(anyhow::Error::msg)
    }
    /// Save the whole state now; this also carries every deferred change.
    pub(crate) fn persist(&self) -> Result<()> {
        // Cleared before the copy: a change made after it sets it again.
        self.persist_pending
            .store(false, std::sync::atomic::Ordering::Release);
        let s = relock(&self.state).clone();
        relock(&self.store).save(&s).inspect_err(|_| {
            self.persist_pending
                .store(true, std::sync::atomic::Ordering::Release);
        })
    }
    pub(crate) fn runtime(&self, id: &str) -> Result<Arc<Mutex<Runtime>>> {
        relock(&self.sessions)
            .get(id)
            .cloned()
            .context("Session is not live")
    }
    pub(crate) fn degraded(&self, message: &str) {
        let mut s = relock(&self.state);
        s.degraded = Some(message.into());
        s.revision = s.revision.saturating_add(1);
    }
    /// Clears a warning that `source` set, after that source succeeds again.
    pub(crate) fn recovered(&self, source: &str) {
        clear_degraded(&mut relock(&self.state), source);
    }
}

/// Clears `degraded` only when its message came from `source` (its prefix),
/// so a recovery does not hide another fault.
pub(crate) fn clear_degraded(state: &mut State, source: &str) {
    if state
        .degraded
        .as_deref()
        .is_some_and(|message| message.starts_with(source))
    {
        state.degraded = None;
        state.revision = state.revision.saturating_add(1);
    }
}

#[cfg(test)]
mod degraded_tests {
    use super::*;

    #[test]
    fn a_recovered_source_clears_only_its_own_warning() {
        let mut state = State {
            degraded: Some("Global history retention: No such file".into()),
            ..State::default()
        };
        clear_degraded(&mut state, "Agent state not saved:");
        assert!(state.degraded.is_some());
        clear_degraded(&mut state, "Global history retention:");
        assert!(state.degraded.is_none());
        assert_eq!(state.revision, 1);
    }
}
