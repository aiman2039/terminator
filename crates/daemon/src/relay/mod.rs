//! iPhone app over a relay (`remote-relay-v1`, `docs/PHONE_RELAY.md`).
//!
//! Off by default. When Settings turn it on, a worker keeps one outbound WSS
//! connection to the relay as the room's daemon. The relay passes opaque
//! bytes; each phone runs a Noise session with the daemon, and the phone
//! operations use the same allowlist as the loopback phone page. Pairing
//! needs the QR secret, the same 6-digit code on both sides and an explicit
//! Approve here.
pub(crate) mod audit;
pub(crate) mod bridge;
mod chat;
mod dialer;
mod engine;
pub(crate) mod gate;
pub(crate) mod gateway;
pub(crate) mod limits;
pub(crate) mod ops;
mod ops_local;
mod ops_types;
mod review;
mod socket;
mod store;
mod stream;
mod swarm;
pub(crate) mod terminal;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use terminator_core::remote_relay::{Connection, Control, Options, Pairing, Reply, Secret, Status};
use terminator_relay_proto::control::MAX_PAIRING_AHEAD_MS;
use terminator_relay_proto::keys;
use terminator_relay_proto::pairing::{PairingSecret, PairingUrl};

use crate::server::{Shared, relock};
use store::{Identity, Store};
pub(crate) use terminal::activity::DoneToday;
pub(crate) use terminal::tap::Tap;

/// A slot closes a little before the relay's 10-minute bound.
const PAIRING_MS: u64 = MAX_PAIRING_AHEAD_MS.saturating_sub(5_000);

/// Requests for the worker that owns the relay session.
pub(crate) enum Command {
    Pair {
        secret: PairingSecret,
        expires_ms: u64,
    },
    /// `code` is the 6-digit code the desktop showed.
    Approve {
        code: String,
    },
    Cancel,
    /// Ends the terminal and chat streams of one device, or of all.
    Stop {
        device: Option<String>,
    },
    /// Cancels one device's review jobs in every live generation.
    CancelReviewDevice {
        device: String,
    },
    /// An audit line from IPC; only the worker writes the log.
    Note(terminator_core::remote_relay::AuditEntry),
}

/// What the GUI sees: connection, pairing and online devices.
#[derive(Default)]
pub(crate) struct View {
    pub(crate) connection: Connection,
    pub(crate) error: Option<String>,
    pub(crate) pairing: Pairing,
    /// The pairing code stays daemon-internal; it is never part of status.
    pub(crate) approve_sas: Option<String>,
    pub(crate) approve_tries: u8,
    pub(crate) online: Vec<String>,
    /// Phone streams open now.
    pub(crate) attached: Vec<terminator_core::remote_relay::Attachment>,
}

/// Constant-time comparison of two short ascii codes.
pub(crate) fn codes_match(actual: &str, typed: &str) -> bool {
    use subtle::ConstantTimeEq as _;
    actual.len() == typed.len() && bool::from(actual.as_bytes().ct_eq(typed.as_bytes()))
}

/// Wrong approval codes before a pairing slot ends.
const APPROVE_TRIES: u8 = 3;

/// Relay state shared by IPC and the worker.
pub(crate) struct Service {
    data: PathBuf,
    authorization_file: PathBuf,
    identity: Mutex<Option<Arc<Identity>>>,
    pub(crate) store: Mutex<Store>,
    pub(crate) view: Mutex<View>,
    commands: Mutex<Vec<Command>>,
    /// Open permission prompts from hooks. Lock after `terminal_operations`
    /// and `state`, before a session runtime.
    pub(crate) gate: Mutex<gate::Gate>,
    /// Serializes authorization changes with a queued new terminal.
    pub(crate) authorization: Mutex<()>,
    /// Per-session commit locks shared by hook application and permission keys.
    session_locks: Mutex<HashMap<String, Weak<Mutex<()>>>>,
    /// `relay-audit.log`; the worker writes it.
    pub(crate) audit: Mutex<audit::Audit>,
    /// Phone terminal and chat streams of this generation. Kept across
    /// relay engine reconnects and ownership changes so the active gateway
    /// can still reach the streams of a draining generation.
    pub(crate) hub: Mutex<terminal::Hub>,
    next_stream: AtomicU32,
    /// The generation that owns each phone stream (its catalog generation
    /// id, or `local` without a catalog).
    pub(crate) stream_owners: Mutex<HashMap<u32, String>>,
    /// Last policy applied to stored device scopes and notice text.
    applied_policy: Mutex<Option<terminator_core::policy::EffectivePolicy>>,
    /// Blocking read-only review work (`remote-review-v1`).
    pub(crate) review: review::worker::Worker,
    /// Notices raised by hooks, queued for an immediate push even when the
    /// desktop dismisses the notice before the next poll.
    push_notices: Mutex<VecDeque<terminator_relay_proto::app::NoticeItem>>,
    /// Per-device/per-op budgets for notice operations.
    pub(crate) notice_limits: Mutex<limits::NoticeLimits>,
}

impl Service {
    /// `data` is the shared data directory: the identity and paired
    /// devices outlive a daemon generation.
    pub(crate) fn new(data: &Path) -> Self {
        Self {
            data: data.to_path_buf(),
            authorization_file: data.join("relay-authorization.lock"),
            identity: Mutex::new(None),
            store: Mutex::new(Store::load(data)),
            view: Mutex::new(View::default()),
            commands: Mutex::new(Vec::new()),
            gate: Mutex::new(gate::Gate::default()),
            authorization: Mutex::new(()),
            session_locks: Mutex::new(HashMap::new()),
            audit: Mutex::new(audit::Audit::new(data)),
            hub: Mutex::new(terminal::Hub::default()),
            next_stream: AtomicU32::new(u32::from_le_bytes(keys::random_bytes::<4>()) | 1),
            stream_owners: Mutex::new(HashMap::new()),
            applied_policy: Mutex::new(None),
            review: review::worker::Worker::new(),
            push_notices: Mutex::new(VecDeque::new()),
            notice_limits: Mutex::new(limits::NoticeLimits::default()),
        }
    }

    /// True when managed policy turns terminal access off or fails closed.
    pub(crate) fn policy_blocks_terminal(&self) -> bool {
        let effective = terminator_core::policy::EffectivePolicy::load();
        policy_blocks_terminal_value(&effective.policy, effective.error.is_some())
    }

    /// Applies the current managed policy to stored Full control devices
    /// whenever the policy value changes. Returns true when the policy
    /// changed, so the worker can close streams and refresh notices.
    pub(crate) fn sync_policy(&self, effective: &terminator_core::policy::EffectivePolicy) -> bool {
        {
            let mut applied = relock(&self.applied_policy);
            if applied.as_ref() == Some(effective) {
                return false;
            }
            *applied = Some(effective.clone());
        }
        let minutes = if effective.error.is_some() {
            0
        } else {
            effective.policy.terminal_control_minutes
        };
        let mut store = relock(&self.store);
        store.reload_if_changed();
        let _ = store.reconcile_policy(terminator_core::now(), minutes);
        true
    }

    /// Queues a newly raised notice for push delivery.
    pub(crate) fn queue_push_notice(&self, item: terminator_relay_proto::app::NoticeItem) {
        let mut queue = relock(&self.push_notices);
        if queue.len() >= 64 {
            queue.pop_front();
        }
        queue.push_back(item);
    }

    pub(crate) fn take_push_notices(&self) -> Vec<terminator_relay_proto::app::NoticeItem> {
        relock(&self.push_notices).drain(..).collect()
    }

    pub(crate) fn clear_push_notices(&self) {
        relock(&self.push_notices).clear();
    }

    /// Reloads the shared device file when another generation changed it.
    pub(crate) fn refresh_store(&self) {
        relock(&self.store).reload_if_changed();
    }

    /// The commit lock of one session, shared by its hook events and its
    /// permission key writes.
    pub(crate) fn session_lock(&self, session: &str) -> Arc<Mutex<()>> {
        let mut locks = relock(&self.session_locks);
        if let Some(lock) = locks.get(session).and_then(Weak::upgrade) {
            return lock;
        }
        locks.retain(|_, lock| lock.strong_count() > 0);
        let lock = Arc::new(Mutex::new(()));
        locks.insert(session.to_owned(), Arc::downgrade(&lock));
        lock
    }

    /// Takes the cross-generation authorization lock.
    pub(crate) fn lock_authorization(&self) -> Result<AuthorizationLock> {
        Self::lock_file(&self.authorization_file)
    }

    /// Takes the authorization lock of one device.
    pub(crate) fn lock_device_authorization(&self, device: &str) -> Result<AuthorizationLock> {
        let name = hex::encode(Sha256::digest(device.as_bytes()));
        Self::lock_file(&self.data.join(format!("relay-auth-{name}.lock")))
    }

    /// Takes every authorization lock a Stop affects.
    pub(crate) fn lock_stop_devices(&self, device: Option<&str>) -> Result<Vec<AuthorizationLock>> {
        let devices: Vec<String> = if let Some(device) = device {
            vec![device.to_owned()]
        } else {
            let mut ids: Vec<String> = relock(&self.store)
                .devices()
                .map(|device| device.id.clone())
                .collect();
            ids.push(String::new());
            ids.sort();
            ids.dedup();
            ids
        };
        devices
            .iter()
            .map(|device| self.lock_device_authorization(device))
            .collect()
    }

    fn lock_file(path: &Path) -> Result<AuthorizationLock> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        file.lock_exclusive()?;
        Ok(AuthorizationLock(file))
    }

    /// A fresh globally unique phone stream id.
    pub(crate) fn next_stream_id(&self) -> u32 {
        loop {
            let id = self.next_stream.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                return id;
            }
        }
    }

    /// The identity key, made on first use.
    pub(crate) fn identity(&self) -> Result<Arc<Identity>> {
        let mut slot = relock(&self.identity);
        if let Some(identity) = slot.as_ref() {
            return Ok(Arc::clone(identity));
        }
        let identity = Arc::new(Identity::load_or_create(&self.data)?);
        *slot = Some(Arc::clone(&identity));
        Ok(identity)
    }

    /// Answers a GUI or CLI request. It only queues work for the worker and
    /// never waits on the socket.
    // sarah-allow(large_function): flat dispatch over every relay control request
    pub(crate) fn control(&self, control: Control, options: &Options) -> Result<Reply> {
        let mut pairing_url = None;
        match control {
            Control::Status => {}
            Control::Pair => {
                ensure!(options.enabled, "Turn on the iPhone app first");
                let effective = terminator_core::policy::EffectivePolicy::load();
                ensure!(
                    effective.policy.relay_allowed(&options.relay_url),
                    "This relay URL is not allowed by your organization"
                );
                let identity = self.identity()?;
                let secret = PairingSecret::generate();
                let now_ms = now_ms();
                let expires_ms = now_ms.saturating_add(PAIRING_MS);
                let url = PairingUrl {
                    relay: options.relay_url.clone(),
                    room_id: identity.room_id.clone(),
                    secret: secret.clone(),
                    fingerprint: keys::fingerprint(&identity.public_key),
                };
                pairing_url = Some(Secret::new(url.to_url()));
                self.queue(Command::Pair { secret, expires_ms });
                let mut view = relock(&self.view);
                view.pairing = Pairing::Waiting {
                    expires: expires_ms / 1000,
                };
                view.approve_sas = None;
                view.approve_tries = 0;
            }
            Control::Approve { code } => {
                let refused = {
                    let mut view = relock(&self.view);
                    if !matches!(view.pairing, Pairing::Confirm { .. }) {
                        Some("No iPhone waits for approval")
                    } else if view
                        .approve_sas
                        .as_deref()
                        .is_none_or(|sas| !codes_match(sas, &code))
                    {
                        view.approve_tries = view.approve_tries.saturating_add(1);
                        if view.approve_tries >= APPROVE_TRIES {
                            view.approve_sas = None;
                            view.approve_tries = 0;
                            view.pairing = Pairing::Failed {
                                reason: "Too many wrong approval codes".into(),
                            };
                            self.queue(Command::Cancel);
                            Some("Too many wrong approval codes")
                        } else {
                            Some("The code does not match the iPhone")
                        }
                    } else {
                        view.approve_tries = 0;
                        None
                    }
                };
                ensure!(refused.is_none(), "{}", refused.unwrap_or_default());
                self.queue(Command::Approve {
                    code: code.trim().to_owned(),
                });
            }
            Control::Cancel => {
                {
                    let mut view = relock(&self.view);
                    view.approve_sas = None;
                    view.approve_tries = 0;
                    view.pairing = Pairing::Idle;
                }
                self.queue(Command::Cancel);
            }
            Control::Revoke { id } => {
                let _device_lock = self.lock_device_authorization(&id)?;
                let _authorization = relock(&self.authorization);
                let _file_lock = self.lock_authorization()?;
                let removed = relock(&self.store).revoke(&id)?;
                ensure!(removed, "No paired iPhone with this ID");
                relock(&self.hub).invalidate(Some(&id));
                self.review.cancel_device(&id);
                self.queue(Command::Note(audit::entry(&id, "revoke", "", "")));
                self.queue(Command::CancelReviewDevice { device: id });
            }
            Control::SetScope { id, scope } => {
                let _device_lock = self.lock_device_authorization(&id)?;
                let _authorization = relock(&self.authorization);
                let _file_lock = self.lock_authorization()?;
                let effective = terminator_core::policy::EffectivePolicy::load();
                ensure!(
                    !(effective.policy.disable_terminal
                        || effective.policy.relay.disabled
                        || effective.error.is_some())
                        || scope == terminator_core::remote_relay::Scope::Notices,
                    "Terminal access is disabled by your organization"
                );
                let expires = if scope == terminator_core::remote_relay::Scope::Control
                    && effective.error.is_none()
                    && effective.policy.terminal_control_minutes > 0
                {
                    terminator_core::now().checked_add(
                        u64::from(effective.policy.terminal_control_minutes).saturating_mul(60),
                    )
                } else {
                    None
                };
                relock(&self.store).set_scope_until(&id, scope, expires)?;
                relock(&self.hub).invalidate(Some(&id));
                self.review.cancel_device(&id);
                self.queue(Command::Note(audit::entry(&id, "scope", "", scope.wire())));
                self.queue(Command::CancelReviewDevice { device: id });
            }
            Control::StopRemote { device } => {
                let _device_locks = self.lock_stop_devices(device.as_deref())?;
                let _authorization = relock(&self.authorization);
                let _file_lock = self.lock_authorization()?;
                relock(&self.hub).invalidate(device.as_deref());
                self.queue(Command::Stop { device });
            }
        }
        Ok(Reply {
            status: self.status(),
            pairing_url,
        })
    }

    fn queue(&self, command: Command) {
        relock(&self.commands).push(command);
    }

    pub(crate) fn take_commands(&self) -> Vec<Command> {
        std::mem::take(&mut *relock(&self.commands))
    }

    pub(crate) fn set_connection(&self, connection: Connection, error: Option<String>) {
        let mut view = relock(&self.view);
        view.connection = connection;
        if error.is_some() || connection == Connection::Connected {
            view.error = error;
        }
        if connection != Connection::Connected {
            view.online.clear();
        }
    }

    pub(crate) fn status(&self) -> Status {
        let (connection, error, pairing, online, attached) = {
            let view = relock(&self.view);
            (
                view.connection,
                view.error.clone(),
                view.pairing.clone(),
                view.online.clone(),
                view.attached.clone(),
            )
        };
        Status {
            connection,
            error,
            pairing,
            devices: relock(&self.store).views(&online),
            attached,
            activity: relock(&self.audit).recent(),
        }
    }
}

pub(crate) struct AuthorizationLock(File);

impl Drop for AuthorizationLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

pub(super) fn policy_blocks_terminal_value(
    policy: &terminator_core::policy::Policy,
    error: bool,
) -> bool {
    error || policy.disable_terminal || policy.relay.disabled
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// Starts the worker that follows `Settings::remote_relay`.
pub(crate) fn start(shared: Weak<Shared>) {
    let _ = std::thread::Builder::new()
        .name("remote-relay".into())
        .spawn(move || socket::run(&shared))
        .context("relay worker");
}
