//! Phone `term_create`: a bounded queue and one worker thread for new local
//! terminals. Every job rechecks access, scope, the project and Stop.
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use terminator_core::Request;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonEvent, error_code};
use terminator_relay_proto::term::error_code as term_code;

use super::{Caller, Env, Hub};
use crate::server::{Shared, relock};

const MINUTE_MS: u64 = 60_000;
/// New terminals per device and per daemon per minute.
const CREATES_PER_DEVICE_PER_MINUTE: usize = 5;
const CREATES_PER_DAEMON_PER_MINUTE: usize = 10;
/// Running or queued new terminals per device and per daemon.
const CREATE_PENDING_PER_DEVICE: usize = 2;
const CREATE_PENDING_PER_DAEMON: usize = 4;
/// Waiting requests of the one create worker.
const CREATE_QUEUE: usize = 8;

/// A `term_create` answer from its worker: peer, request id, device, result.
pub(super) type Created = Arc<Mutex<Vec<([u8; 16], u64, String, Result<String, String>)>>>;

pub(super) struct CreateJob {
    peer: [u8; 16],
    request: u64,
    device: String,
    project: String,
    stop: (u64, u64),
}

/// One worker thread for new terminals, with a bounded queue.
pub(super) struct Creator {
    tx: SyncSender<CreateJob>,
}

#[derive(Default)]
pub(super) struct CreateState {
    creator: Option<Creator>,
    times_device: HashMap<String, VecDeque<u64>>,
    times_all: VecDeque<u64>,
    pending_device: HashMap<String, usize>,
    pending_all: usize,
}

impl CreateState {
    fn prune(&mut self, now_ms: u64) {
        for times in self.times_device.values_mut() {
            while times
                .front()
                .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
            {
                times.pop_front();
            }
        }
        while self
            .times_all
            .front()
            .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
        {
            self.times_all.pop_front();
        }
    }

    fn allow(&mut self, device: &str, now_ms: u64) -> Result<(), &'static str> {
        self.prune(now_ms);
        let device_times = self.times_device.get(device).map_or(0, VecDeque::len);
        let device_pending = self.pending_device.get(device).copied().unwrap_or(0);
        if device_times >= CREATES_PER_DEVICE_PER_MINUTE
            || self.times_all.len() >= CREATES_PER_DAEMON_PER_MINUTE
            || device_pending >= CREATE_PENDING_PER_DEVICE
            || self.pending_all >= CREATE_PENDING_PER_DAEMON
        {
            return Err(term_code::LIMIT);
        }
        Ok(())
    }

    fn attempt(&mut self, device: &str, now_ms: u64) {
        self.times_device
            .entry(device.to_owned())
            .or_default()
            .push_back(now_ms);
        self.times_all.push_back(now_ms);
    }

    fn accepted(&mut self, device: &str) {
        let pending = self.pending_device.entry(device.to_owned()).or_default();
        *pending = pending.saturating_add(1);
        self.pending_all = self.pending_all.saturating_add(1);
    }

    fn finish(&mut self, device: &str) {
        let left = self.pending_device.get_mut(device);
        if let Some(count) = left {
            *count = count.saturating_sub(1);
        }
        self.pending_all = self.pending_all.saturating_sub(1);
    }
}

impl Hub {
    /// A new local shell in `project`, made off the relay worker; the
    /// answer comes as a `term_created` event.
    pub(super) fn create(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, project): (u64, &str),
    ) -> Result<(), &'static str> {
        // Count every attempt before any project lookup or helper thread, so
        // an unknown project cannot be probed without hitting the budget.
        self.creates.allow(caller.device, env.now_ms)?;
        self.creates.attempt(caller.device, env.now_ms);
        let local = relock(&env.shared.state)
            .projects
            .iter()
            .any(|p| p.id == project);
        if !local {
            return Err(error_code::NOT_FOUND);
        }
        if self.creates.creator.is_none() {
            let (tx, rx) = mpsc::sync_channel::<CreateJob>(CREATE_QUEUE);
            let shared = Arc::downgrade(env.shared);
            let created = Arc::clone(&self.created);
            let spawned = std::thread::Builder::new()
                .name("relay-create".into())
                .spawn(move || create_worker(shared, rx, created));
            if spawned.is_err() {
                return Err(term_code::LIMIT);
            }
            self.creates.creator = Some(Creator { tx });
        }
        let job = CreateJob {
            peer: caller.peer,
            request: id,
            device: caller.device.to_owned(),
            project: project.to_owned(),
            stop: (
                self.all_stops,
                self.stops.get(caller.device).copied().unwrap_or(0),
            ),
        };
        let sent = match self
            .creates
            .creator
            .as_ref()
            .map(|creator| creator.tx.try_send(job))
        {
            Some(Ok(())) => Ok(()),
            Some(Err(mpsc::TrySendError::Full(_))) => Err(()),
            Some(Err(mpsc::TrySendError::Disconnected(_))) => {
                self.creates.creator = None;
                Err(())
            }
            None => Err(()),
        };
        if sent.is_err() {
            return Err(term_code::LIMIT);
        }
        self.creates.accepted(caller.device);
        self.audit(env, caller.device, ("term_create", "", project));
        Ok(())
    }

    /// Drops finished `term_create` answers for a disconnected peer.
    pub(super) fn prune_created(&mut self, peer: [u8; 16]) {
        let removed: Vec<String> = {
            let mut done = relock(&self.created);
            let mut keep = Vec::with_capacity(done.len());
            let mut removed = Vec::new();
            for entry in done.drain(..) {
                if entry.0 == peer {
                    removed.push(entry.2);
                } else {
                    keep.push(entry);
                }
            }
            *done = keep;
            removed
        };
        for device in removed {
            self.creates.finish(&device);
        }
    }

    pub(super) fn prune_created_all(&mut self) {
        let removed = std::mem::take(&mut *relock(&self.created));
        for (_, _, device, _) in removed {
            self.creates.finish(&device);
        }
    }

    /// Sends finished `term_create` answers.
    pub(super) fn tick_created(&mut self) {
        let done = std::mem::take(&mut *relock(&self.created));
        for (peer, request, device, result) in done {
            self.creates.finish(&device);
            let (session, error) = match result {
                Ok(session) => (Some(session), None),
                Err(error) => (None, Some(error)),
            };
            let event = DaemonEvent::TermCreated {
                request,
                session,
                error,
            };
            self.event(peer, event);
        }
    }

    #[cfg(test)]
    pub(crate) fn created_pending(&self) -> usize {
        relock(&self.created).len()
    }

    #[cfg(test)]
    pub(crate) fn created_active(&self) -> usize {
        self.creates.pending_all
    }
}

/// Checks that a queued new terminal is still allowed when it runs.
fn create_allowed(shared: &Shared, job: &CreateJob) -> Result<(), String> {
    let service = &shared.remote_relay;
    if service.policy_blocks_terminal() {
        return Err("Terminal access is off".to_owned());
    }
    service.refresh_store();
    let store = relock(&service.store);
    if store.find(&job.device).is_none() {
        return Err("The device is not paired".to_owned());
    }
    if store.scope(&job.device) < Scope::Control {
        return Err("The device scope does not allow this".to_owned());
    }
    drop(store);
    {
        let state = relock(&shared.state);
        let options = &state.settings.remote_relay;
        if !options.enabled || !options.terminal {
            return Err("Terminal access is off".to_owned());
        }
        if !state
            .projects
            .iter()
            .any(|project| project.id == job.project)
        {
            return Err("Unknown project".to_owned());
        }
    }
    {
        let hub = relock(&service.hub);
        if hub.all_stops != job.stop.0
            || hub.stops.get(&job.device).copied().unwrap_or(0) != job.stop.1
        {
            return Err("The phone stopped".to_owned());
        }
    }
    Ok(())
}

/// Runs queued new terminals one at a time and keeps each answer.
fn create_worker(shared: Weak<Shared>, rx: mpsc::Receiver<CreateJob>, created: Created) {
    while let Ok(job) = rx.recv() {
        let result = shared.upgrade().map_or_else(
            || Err("The daemon is closing".to_owned()),
            |shared| create_one(&shared, &job),
        );
        relock(&created).push((job.peer, job.request, job.device, result));
    }
}

fn create_one(shared: &Arc<Shared>, job: &CreateJob) -> Result<String, String> {
    let _authorization = relock(&shared.remote_relay.authorization);
    let _file_lock = shared
        .remote_relay
        .lock_authorization()
        .map_err(|error| error.to_string())?;
    create_allowed(shared, job)?;
    let request = Request::Create {
        project: job.project.clone(),
        cwd: None,
        file: None,
        line: None,
        column: None,
        editor: false,
    };
    match shared.handle(request) {
        Ok(terminator_core::Response::Created(session)) => Ok(session.id),
        Ok(_) => Err("unexpected answer".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminator_relay_proto::LocalSigner;
    use terminator_relay_proto::control::DeviceEntry;

    #[test]
    fn a_queued_create_rechecks_access_scope_project_and_stop() {
        let (_dir, shared) = crate::relay::tests::shared_fixture();
        let signer = LocalSigner::generate();
        let entry = DeviceEntry::new(&signer.public_key_bytes(), "phone").unwrap();
        let device = entry.id.clone();
        relock(&shared.remote_relay.store)
            .add(entry, 1, &[7; 32])
            .unwrap();
        relock(&shared.remote_relay.store)
            .set_scope(&device, Scope::Control)
            .unwrap();
        relock(&shared.state).settings.remote_relay.enabled = true;
        relock(&shared.state).settings.remote_relay.terminal = true;
        let project = relock(&shared.state).projects[0].id.clone();
        let job = |stop: (u64, u64)| CreateJob {
            peer: [0; 16],
            request: 1,
            device: device.clone(),
            project: project.clone(),
            stop,
        };
        let stop = (0, 0);
        assert!(create_allowed(&shared, &job(stop)).is_ok());
        relock(&shared.remote_relay.store)
            .set_scope(&device, Scope::View)
            .unwrap();
        assert!(create_allowed(&shared, &job(stop)).is_err());
        relock(&shared.remote_relay.store)
            .set_scope(&device, Scope::Control)
            .unwrap();
        relock(&shared.remote_relay.hub).invalidate(Some(&device));
        assert!(create_allowed(&shared, &job(stop)).is_err());
        let (all_stops, device_stop) = {
            let hub = relock(&shared.remote_relay.hub);
            (hub.all_stops, hub.stops.get(&device).copied().unwrap_or(0))
        };
        let current = (all_stops, device_stop);
        assert!(create_allowed(&shared, &job(current)).is_ok());
        relock(&shared.state).settings.remote_relay.terminal = false;
        assert!(create_allowed(&shared, &job(current)).is_err());
        relock(&shared.state).settings.remote_relay.terminal = true;
        relock(&shared.remote_relay.store).revoke(&device).unwrap();
        assert!(create_allowed(&shared, &job(current)).is_err());
    }
}
