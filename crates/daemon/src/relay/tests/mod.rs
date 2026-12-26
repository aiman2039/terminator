mod activity;
mod blocked_key;
mod chat;
mod control;
mod fake;
mod gateway;
mod permission;
mod permission_details;
mod pushes;
mod review;
mod review_rev;
mod swarm;
mod terminal;
mod worker_limits;
mod writer;

use super::engine::{Ctx, Engine};
use super::identity::Identity;
use super::ops::{self, SharedHost};
use super::store::Store;
use crate::remote_reply::tests::{Capture, runtime, seed};
use crate::server::{Shared, relock};
use fake::{FakeRelay, Phone, handshake};
use std::sync::Arc;
use terminator_core::remote_relay::{Control, Options, Pairing};
use terminator_core::*;
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, PhoneOp, Response, error_code};
use terminator_relay_proto::control::DeviceEntry;
use terminator_relay_proto::keys;
use terminator_relay_proto::pairing::PairingUrl;
use terminator_relay_proto::push::{self, PushTarget};
use terminator_relay_proto::session::PairingProof;

struct Fixture {
    _dir: tempfile::TempDir,
    shared: Arc<Shared>,
    typed: Capture,
}

/// The shared daemon of one fixture, for module unit tests.
pub(crate) fn shared_fixture() -> (tempfile::TempDir, Arc<Shared>) {
    let f = fixture();
    (f._dir, f.shared)
}

/// A daemon with one live session whose Codex agent waits for input on
/// notice `n1` (the phone page fixture).
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::at(dir.path().join("data"));
    paths.init().unwrap();
    let helper =
        crate::helper::Helper::stage(&crate::helper::fixture_source(), &paths.data).unwrap();
    let (store, mut state) = crate::storage::Store::open(&paths).unwrap();
    seed(&mut state, true);
    state.settings.remote_relay = options();
    let shared = crate::startup::start_shared(crate::startup::StartInput {
        helper,
        catalog_paths: None,
        store,
        state,
        paths,
        auth: "fixture".into(),
    })
    .shared;
    let typed = Capture::default();
    relock(&shared.sessions).insert("s1".into(), runtime(&typed));
    Fixture {
        _dir: dir,
        shared,
        typed,
    }
}

fn options() -> Options {
    Options {
        enabled: true,
        relay_url: "wss://relay.test".into(),
        include_text: false,
        terminal: false,
    }
}

impl Fixture {
    fn typed(&self) -> Vec<u8> {
        self.typed.0.lock().unwrap().clone()
    }

    /// Waits until the writer typed at least `len` bytes.
    fn wait_typed(&self, len: usize) -> Vec<u8> {
        let deadline = std::time::Instant::now()
            .checked_add(std::time::Duration::from_secs(5))
            .unwrap_or_else(std::time::Instant::now);
        while self.typed().len() < len && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.typed()
    }

    fn control(&self, control: Control) -> anyhow::Result<terminator_core::remote_relay::Reply> {
        self.shared.remote_relay.control(control, &options())
    }

    fn pairing(&self) -> Pairing {
        self.shared.remote_relay.status().pairing
    }
}

/// Holds the session writer in its first PTY write until opened.
#[derive(Clone)]
pub(super) struct Unblock(Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

impl Unblock {
    pub(super) fn open(&self) {
        let (lock, cv) = &*self.0;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
}

struct GateWriter {
    typed: Capture,
    started: Option<std::sync::mpsc::SyncSender<()>>,
    gate: Unblock,
}

impl std::io::Write for GateWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(started) = self.started.take() {
            let _ = started.send(());
        }
        let (lock, cv) = &*self.gate.0;
        let mut open = lock.lock().unwrap();
        while !*open {
            open = cv.wait(open).unwrap();
        }
        self.typed.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Replaces the session writer with one that blocks on its first write.
pub(super) fn blocking_writer(
    shared: &Arc<Shared>,
    session: &str,
    typed: Capture,
) -> (Unblock, std::sync::mpsc::Receiver<()>) {
    let runtime = shared.runtime(session).unwrap();
    let pair = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let gate = Unblock(Arc::clone(&pair));
    let (started, rx) = std::sync::mpsc::sync_channel(1);
    relock(&runtime).writer = Arc::new(std::sync::Mutex::new(Box::new(GateWriter {
        typed,
        started: Some(started),
        gate,
    })));
    (Unblock(pair), rx)
}

/// `offset_ms` after the wall clock now.
fn ctx<'a>(f: &'a Fixture, host: &'a SharedHost, offset_ms: u64) -> Ctx<'a> {
    Ctx {
        service: &f.shared.remote_relay,
        host,
        include_text: false,
        terminal: false,
        now_ms: super::now_ms().saturating_add(offset_ms),
    }
}

/// Ticks the engine until the phone receives a response.
fn wait_response(
    phone: &mut Phone,
    relay: &mut FakeRelay,
    engine: &mut Engine,
    c: &Ctx<'_>,
) -> Response {
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(5))
        .unwrap_or_else(std::time::Instant::now);
    loop {
        let messages = phone.messages(relay);
        if let Some(response) = messages.into_iter().find_map(|message| match message {
            DaemonMessage::Response(response) => Some(response),
            DaemonMessage::Event(_) => None,
        }) {
            return response;
        }
        assert!(std::time::Instant::now() < deadline, "no response");
        engine.tick(c);
        relay.pump(engine, c);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn identity_key_is_made_once_and_kept_private() {
    let dir = tempfile::tempdir().unwrap();
    let first = Identity::load_or_create(dir.path()).unwrap();
    let again = Identity::load_or_create(dir.path()).unwrap();
    assert_eq!(first.public_key, again.public_key);
    assert_eq!(first.room_id, keys::room_id(&first.public_key).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("relay-identity.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[cfg(unix)]
#[test]
fn identity_refuses_a_symlink_and_tightens_a_permissive_key_file() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let signer = LocalSigner::generate();
    let secret = signer.secret_bytes();
    let target = dir.path().join("real-key");
    std::fs::write(&target, &secret[..]).unwrap();
    symlink(&target, dir.path().join("relay-identity.key")).unwrap();
    assert!(
        Identity::load_or_create(dir.path()).is_err(),
        "symlink identity is refused"
    );
    assert_eq!(std::fs::read(&target).unwrap(), &secret[..]);

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("relay-identity.key");
    std::fs::write(&file, &secret[..]).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let identity = Identity::load_or_create(dir.path()).unwrap();
    assert_eq!(identity.public_key, signer.public_key_bytes());
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_stale_generation_never_rolls_back_push_seq_or_a_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let mut active = Store::load(dir.path());
    let phone = LocalSigner::generate();
    let other = LocalSigner::generate();
    let id = active
        .add(
            DeviceEntry::new(&phone.public_key_bytes(), "iPhone").unwrap(),
            5,
            &[7; 32],
        )
        .unwrap();
    let other_id = active
        .add(
            DeviceEntry::new(&other.public_key_bytes(), "Other").unwrap(),
            6,
            &[8; 32],
        )
        .unwrap();
    // A second generation loads the same file, then the first moves on.
    let mut stale = Store::load(dir.path());
    let first = active.next_seq(&id).unwrap();
    let second = active.next_seq(&id).unwrap();
    assert_eq!(second, first + 1);
    let third = stale.next_seq(&id).unwrap();
    assert!(third > second, "a push nonce is never reused");
    // A revoke in one generation survives a later write in the other.
    assert!(stale.revoke(&other_id).unwrap());
    assert!(active.next_seq(&id).unwrap() > third);
    active.bump_version().unwrap();
    assert!(active.find(&other_id).is_none(), "revoke is not undone");
    assert!(Store::load(dir.path()).find(&other_id).is_none());
    // A damaged file is never replaced with an empty list by a write.
    std::fs::write(dir.path().join("relay-devices.json"), b"{damaged").unwrap();
    assert!(active.next_seq(&id).is_err());
    assert!(
        active.find(&id).is_some(),
        "memory keeps the last good copy"
    );
}

#[cfg(unix)]
#[test]
fn device_store_refuses_a_symlink_and_tightens_a_permissive_file() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path());
    let phone = LocalSigner::generate();
    let id = store
        .add(
            DeviceEntry::new(&phone.public_key_bytes(), "iPhone").unwrap(),
            5,
            &[9; 32],
        )
        .unwrap();
    let file = dir.path().join("relay-devices.json");
    let real = dir.path().join("real-devices.json");
    std::fs::rename(&file, &real).unwrap();
    symlink(&real, &file).unwrap();
    assert!(
        Store::load(dir.path()).find(&id).is_none(),
        "symlink devices file grants no device"
    );
    std::fs::remove_file(&file).unwrap();
    std::fs::rename(&real, &file).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let loaded = Store::load(dir.path());
    assert!(loaded.find(&id).is_some());
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn device_changes_raise_the_list_version_and_survive_a_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path());
    let phone = LocalSigner::generate();
    let id = store
        .add(
            DeviceEntry::new(&phone.public_key_bytes(), "My\niPhone").unwrap(),
            5,
            &[7; 32],
        )
        .unwrap();
    assert_eq!(store.list().version, 1);
    store.set_apns(&id, "abcd").unwrap();
    let first = store.next_seq(&id).unwrap();
    let mut store = Store::load(dir.path());
    assert_eq!(store.find(&id).unwrap().name, "MyiPhone");
    assert!(store.views(&[]).first().unwrap().push);
    assert!(store.next_seq(&id).unwrap() > first, "seq is never reused");
    assert!(store.revoke(&id).unwrap());
    assert!(!store.revoke(&id).unwrap());
    assert_eq!(store.list().version, 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("relay-devices.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    std::fs::write(dir.path().join("relay-devices.json"), b"{damaged").unwrap();
    assert_eq!(Store::load(dir.path()).list().devices.len(), 0);
}

#[test]
fn policy_blocks_terminal_for_terminal_relay_disable_and_policy_error() {
    let policy = |text: &str| terminator_core::policy::Policy::parse(text).unwrap();
    assert!(super::policy_blocks_terminal_value(
        &policy("version = 1\ndisable_terminal = true\n"),
        false
    ));
    assert!(super::policy_blocks_terminal_value(
        &policy("version = 1\n[relay]\ndisabled = true\n"),
        false
    ));
    assert!(super::policy_blocks_terminal_value(
        &terminator_core::policy::Policy::default(),
        true
    ));
    assert!(!super::policy_blocks_terminal_value(
        &terminator_core::policy::Policy::default(),
        false
    ));
}

#[test]
fn policy_changes_reconcile_existing_full_control_expiry() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path());
    let phone = LocalSigner::generate();
    let id = store
        .add(
            DeviceEntry::new(&phone.public_key_bytes(), "iPhone").unwrap(),
            5,
            &[4; 32],
        )
        .unwrap();
    store
        .set_scope(&id, terminator_core::remote_relay::Scope::Control)
        .unwrap();
    let at = 1_000;
    assert!(store.reconcile_policy(at, 30).unwrap());
    assert_eq!(
        store.find(&id).unwrap().scope_expires,
        Some(at.saturating_add(30 * 60))
    );
    assert!(store.reconcile_policy(at + 10, 10).unwrap());
    assert_eq!(
        store.find(&id).unwrap().scope_expires,
        Some(at + 10 + 10 * 60),
        "shorter policy clamps existing expiry"
    );
    assert!(store.reconcile_policy(at + 11, 0).unwrap());
    assert_eq!(store.find(&id).unwrap().scope_expires, None);
    store.reconcile_policy(at + 12, 5).unwrap();
    assert!(store.reconcile_policy(at + 12 + 5 * 60 + 1, 5).unwrap());
    assert_eq!(
        store.find(&id).unwrap().scope,
        terminator_core::remote_relay::Scope::View
    );
    let reloaded = Store::load(dir.path());
    assert_eq!(
        reloaded.find(&id).unwrap().scope,
        terminator_core::remote_relay::Scope::View
    );
}

#[test]
fn service_sync_policy_clamps_existing_control() {
    let dir = tempfile::tempdir().unwrap();
    let service = crate::relay::Service::new(dir.path());
    let phone = LocalSigner::generate();
    let id = relock(&service.store)
        .add(
            DeviceEntry::new(&phone.public_key_bytes(), "iPhone").unwrap(),
            5,
            &[5; 32],
        )
        .unwrap();
    relock(&service.store)
        .set_scope(&id, terminator_core::remote_relay::Scope::Control)
        .unwrap();
    let policy =
        terminator_core::policy::Policy::parse("version = 1\nterminal_control_minutes = 20\n")
            .unwrap();
    let effective = terminator_core::policy::EffectivePolicy {
        policy,
        source: None,
        error: None,
    };
    service.sync_policy(&effective);
    assert!(
        relock(&service.store)
            .find(&id)
            .unwrap()
            .scope_expires
            .is_some()
    );
}

#[test]
fn expired_full_control_drops_to_view() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path());
    let phone = LocalSigner::generate();
    let id = store
        .add(
            DeviceEntry::new(&phone.public_key_bytes(), "iPhone").unwrap(),
            5,
            &[3; 32],
        )
        .unwrap();
    store
        .set_scope_until(&id, terminator_core::remote_relay::Scope::Control, Some(0))
        .unwrap();
    assert_eq!(store.scope(&id), terminator_core::remote_relay::Scope::View);
    assert_eq!(
        store.views(&[]).first().unwrap().scope,
        terminator_core::remote_relay::Scope::View
    );
    assert!(store.views(&[]).first().unwrap().scope_expires.is_none());
}

#[test]
fn a_reply_is_typed_without_enter_and_a_stale_reply_types_nothing() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let stale = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_permission".into(),
        text: "yes".into(),
    };
    let answer = ops::answer(&host, (1, stale), (false, false), ("", "iPhone"));
    assert_eq!(answer.error.as_deref(), Some(error_code::STALE));
    assert_eq!(f.typed().len(), 0);
    let unknown = PhoneOp::Peek {
        notice: "other".into(),
    };
    let answer = ops::answer(&host, (2, unknown), (true, false), ("", "iPhone"));
    assert_eq!(answer.error.as_deref(), Some(error_code::NOT_FOUND));
    // Without the notice-text switch a peek is refused before any lookup.
    let listed = PhoneOp::Peek {
        notice: "n1".into(),
    };
    let answer = ops::answer(&host, (2, listed), (false, false), ("", "iPhone"));
    assert_eq!(answer.error.as_deref(), Some(error_code::UNSUPPORTED));
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "yes please".into(),
    };
    assert!(ops::answer(&host, (3, reply), (false, false), ("", "iPhone")).ok);
    assert_eq!(f.wait_typed(10), b"yes please");
}

#[test]
fn a_notice_reply_is_typed_off_the_relay_worker() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let (unblock, _started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "yes please".into(),
    };
    let start = std::time::Instant::now();
    assert!(ops::answer(&host, (1, reply), (false, false), ("", "iPhone")).ok);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "the relay worker must not wait for a full PTY"
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(f.typed().is_empty(), "the reply waits in the writer queue");
    unblock.open();
    assert_eq!(f.wait_typed(10), b"yes please");
}

#[test]
fn a_reply_is_bound_to_its_notice_when_it_runs() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let (unblock, started) = blocking_writer(&f.shared, "s1", f.typed.clone());
    let reply = |text: &str| PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: text.into(),
    };
    assert!(ops::answer(&host, (1, reply("ok")), (false, false), ("", "iPhone")).ok);
    started
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("first write started");
    assert!(ops::answer(&host, (2, reply("no")), (false, false), ("", "iPhone")).ok);
    relock(&f.shared.state).notifications[0].dismissed = true;
    unblock.open();
    assert_eq!(f.wait_typed(2), b"ok");
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(f.typed(), b"ok", "a dismissed notice takes no queued reply");
}

#[test]
fn an_idle_writer_without_streams_exits_and_respawns() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "ok".into(),
    };
    assert!(ops::answer(&host, (1, reply.clone()), (false, false), ("", "iPhone")).ok);
    assert_eq!(f.wait_typed(2), b"ok");
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(3))
        .unwrap_or_else(std::time::Instant::now);
    while relock(&f.shared.remote_relay.hub).writer_count() != 0 {
        assert!(std::time::Instant::now() < deadline, "writer did not exit");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(ops::answer(&host, (2, reply), (false, false), ("", "iPhone")).ok);
    assert_eq!(f.wait_typed(4), b"okok", "a new writer starts after exit");
}

#[test]
fn ping_is_ok_without_notices_and_capabilities_include_it() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let pong = ops::answer(&host, (1, PhoneOp::Ping), (false, false), ("", ""));
    assert!(pong.ok);
    assert_eq!(pong.id, 1);
    assert!(pong.items.is_none());
    assert!(pong.capabilities.is_none());
    let list = ops::answer(&host, (2, PhoneOp::List), (false, false), ("", ""));
    let caps = list.capabilities.unwrap();
    assert!(caps.iter().any(|c| c == "relay-ping-v1"));
}

#[test]
fn notice_text_is_listed_only_with_the_opt_in() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let hidden = ops::answer(&host, (1, PhoneOp::List), (false, false), ("", ""))
        .items
        .unwrap();
    assert_eq!(hidden[0].state, "waiting_input");
    assert_eq!(hidden[0].text, None);
    relock(&f.shared.state).settings.remote_relay.include_text = true;
    let shown = ops::answer(&host, (2, PhoneOp::List), (true, false), ("", ""))
        .items
        .unwrap();
    assert_eq!(shown[0].text.as_deref(), Some("private question"));
}

#[test]
fn relay_error_after_ok_keeps_the_connection() {
    use terminator_core::remote_relay::Connection;
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(identity);
    let push_failed = r#"{"t":"error","code":"push_failed","seq":3,"status":0}"#;
    engine.on_text(push_failed, &ctx(&f, &host, 0));
    let before = f.shared.remote_relay.status();
    assert_eq!(before.connection, Connection::Connecting, "refused hello");
    let mut relay = FakeRelay::new(&f.shared.remote_relay.identity().unwrap().public_key);
    relay.daemon_connects();
    relay.pump(&mut engine, &ctx(&f, &host, 0));
    engine.on_text(push_failed, &ctx(&f, &host, 0));
    let status = f.shared.remote_relay.status();
    assert_eq!(status.connection, Connection::Connected);
    assert!(status.error.unwrap().contains("PushFailed"));
}

#[test]
fn pairing_needs_the_qr_secret_and_the_same_code_before_approve() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    relay.daemon_connects();
    relay.pump(&mut engine, &ctx(&f, &host, 0));
    assert!(engine.ready());

    let url = f.control(Control::Pair).unwrap().pairing_url.unwrap();
    let qr = PairingUrl::parse(url.expose()).unwrap();
    assert_eq!(qr.room_id, relay.room());
    let c = ctx(&f, &host, 0);
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(relay.slot.is_open());

    let phone_key = LocalSigner::generate();
    let conn = relay.connect_pairing(&qr.secret.token().unwrap()).unwrap();
    let proof = PairingProof {
        secret: &qr.secret,
        device_name: "Test iPhone",
    };
    let mut phone = handshake(
        &mut relay,
        (&mut engine, &c),
        (conn, &phone_key),
        Some(proof),
    )
    .unwrap();
    let Pairing::Confirm { name, .. } = f.pairing() else {
        panic!("no code shown: {:?}", f.pairing());
    };
    assert_eq!(name.as_str(), "Test iPhone");
    let sas = phone.sas.clone();
    // A pairing session gets no operations before Approve.
    assert_eq!(
        phone
            .ask(&mut relay, (&mut engine, &c), PhoneOp::List)
            .len(),
        0
    );
    assert_eq!(relay.devices.devices.len(), 0);
    assert!(
        f.control(Control::Approve {
            code: "000000x".into()
        })
        .is_err()
    );

    f.control(Control::Approve { code: sas }).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert_eq!(
        f.pairing(),
        Pairing::Done {
            name: "Test iPhone".into()
        }
    );
    assert_eq!(relay.devices.devices.len(), 1);
    assert!(!relay.slot.is_open());
    assert!(
        relay
            .last_pairing
            .as_ref()
            .is_some_and(|slot| !slot.is_open() && slot.version.is_some()),
        "new relay gets the versioned close frame"
    );
    let paired = phone.messages(&mut relay);
    assert!(matches!(
        paired.as_slice(),
        [DaemonMessage::Event(DaemonEvent::Paired { .. })]
    ));
    assert_eq!(f.shared.remote_relay.status().devices.len(), 1);
}

#[test]
fn a_wrong_qr_secret_or_cancel_ends_pairing_without_a_device() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let c = ctx(&f, &host, 0);
    relay.daemon_connects();
    relay.pump(&mut engine, &c);

    let url = f.control(Control::Pair).unwrap().pairing_url.unwrap();
    let qr = PairingUrl::parse(url.expose()).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    let conn = relay.connect_pairing(&qr.secret.token().unwrap()).unwrap();
    let wrong = terminator_relay_proto::pairing::PairingSecret::generate();
    let proof = PairingProof {
        secret: &wrong,
        device_name: "Intruder",
    };
    handshake(
        &mut relay,
        (&mut engine, &c),
        (conn, &LocalSigner::generate()),
        Some(proof),
    );
    assert!(matches!(f.pairing(), Pairing::Failed { .. }));
    assert_eq!(relay.devices.devices.len(), 0);

    let url = f.control(Control::Pair).unwrap().pairing_url.unwrap();
    let qr = PairingUrl::parse(url.expose()).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    let conn = relay.connect_pairing(&qr.secret.token().unwrap()).unwrap();
    let proof = PairingProof {
        secret: &qr.secret,
        device_name: "iPhone",
    };
    let mut phone = handshake(
        &mut relay,
        (&mut engine, &c),
        (conn, &LocalSigner::generate()),
        Some(proof),
    )
    .unwrap();
    f.control(Control::Cancel).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(matches!(
        phone.messages(&mut relay).as_slice(),
        [DaemonMessage::Event(DaemonEvent::PairingRejected)]
    ));
    assert_eq!(relay.devices.devices.len(), 0);

    // The slot closes by itself after 10 minutes.
    f.control(Control::Pair).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(relay.slot.is_open());
    let late = ctx(&f, &host, 11 * 60 * 1000);
    engine.tick(&late);
    relay.pump(&mut engine, &late);
    assert!(!relay.slot.is_open());
    assert!(matches!(f.pairing(), Pairing::Failed { .. }));
}

/// Pairs one phone and connects it again as a paired device.
fn paired_phone(
    f: &Fixture,
    host: &SharedHost,
    (engine, relay): (&mut Engine, &mut FakeRelay),
    key: &LocalSigner,
) -> Phone {
    let c = ctx(f, host, 0);
    relay.daemon_connects();
    relay.pump(engine, &c);
    let url = f.control(Control::Pair).unwrap().pairing_url.unwrap();
    let qr = PairingUrl::parse(url.expose()).unwrap();
    engine.tick(&c);
    relay.pump(engine, &c);
    let conn = relay.connect_pairing(&qr.secret.token().unwrap()).unwrap();
    let proof = PairingProof {
        secret: &qr.secret,
        device_name: "iPhone",
    };
    let phone = handshake(relay, (engine, &c), (conn, key), Some(proof)).unwrap();
    f.control(Control::Approve { code: phone.sas }).unwrap();
    engine.tick(&c);
    relay.pump(engine, &c);
    let conn = relay.connect_device(key).unwrap();
    handshake(relay, (engine, &c), (conn, key), None).unwrap()
}

#[test]
fn a_paired_iphone_lists_replies_dismisses_gets_pushes_and_revoke_kicks_it() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    let c = ctx(&f, &host, 0);

    let first = phone.messages(&mut relay);
    assert!(
        matches!(first.as_slice(), [DaemonMessage::Event(DaemonEvent::Notices { items, .. })] if items[0].id == "n1")
    );
    let reply = |text: &str, state: &str| PhoneOp::Reply {
        notice: "n1".into(),
        state: state.into(),
        text: text.into(),
    };
    let answer = phone.ask(
        &mut relay,
        (&mut engine, &c),
        reply("ok\r\n", "waiting_input"),
    );
    assert!(answer.is_empty(), "reply is deferred until the writer runs");
    assert_eq!(f.wait_typed(2), b"ok", "typed without Enter");
    let answer = wait_response(&mut phone, &mut relay, &mut engine, &c);
    assert!(answer.ok, "{answer:?}");
    let answer = phone.ask(
        &mut relay,
        (&mut engine, &c),
        reply("no", "waiting_permission"),
    );
    assert!(matches!(
        answer.as_slice(),
        [DaemonMessage::Response(Response { error: Some(e), .. })] if e == error_code::STALE
    ));
    assert_eq!(f.typed(), b"ok");

    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &c), token);
    let tick = ctx(&f, &host, 10_000);
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    phone.messages(&mut relay);
    let first = relock(&f.shared.state).notifications[0].clone();
    relock(&f.shared.state).notifications.push(Notification {
        id: "n2".into(),
        created: 2,
        ..first
    });
    let tick = ctx(&f, &host, 20_000);
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    assert!(matches!(
        phone.messages(&mut relay).as_slice(),
        [DaemonMessage::Event(DaemonEvent::Notices { items, .. })] if items.len() == 2
    ));
    let [pushed] = relay.pushes.as_slice() else {
        panic!("one push expected: {:?}", relay.pushes);
    };
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    let stored = relock(&f.shared.remote_relay.store)
        .find(&device)
        .unwrap()
        .clone();
    let push_key = keys::unb64_array::<32>(&stored.push_key).unwrap();
    let target = PushTarget {
        key: &push_key,
        room_id: relay.room(),
        device_id: &device,
    };
    let (first_seq, alert) = push::open(target, &pushed.payload).unwrap();
    assert_eq!((alert.notice.as_deref(), alert.body), (Some("n2"), None));

    // A notice dismissed by desktop focus before the next poll still pushes.
    f.shared
        .remote_relay
        .queue_push_notice(terminator_relay_proto::app::NoticeItem {
            id: "dismissed-early".into(),
            agent: "claude".into(),
            project: "demo".into(),
            project_id: None,
            state: "waiting_input".into(),
            created_ms: 0,
            text: Some("private question".into()),
            permission: None,
            session: None,
        });
    let tick = ctx(&f, &host, 30_000);
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    let pushed = relay.pushes.last().expect("queued notice push");
    let target = PushTarget {
        key: &push_key,
        room_id: relay.room(),
        device_id: &device,
    };
    let (seq, alert) = push::open(target, &pushed.payload).unwrap();
    assert_eq!(
        (seq, alert.notice.as_deref(), alert.body),
        (first_seq + 1, Some("dismissed-early"), None)
    );

    let answer = phone.ask(
        &mut relay,
        (&mut engine, &c),
        PhoneOp::Dismiss {
            notice: "n1".into(),
        },
    );
    assert!(matches!(
        answer.as_slice(),
        [DaemonMessage::Response(Response { ok: true, .. })]
    ));
    assert!(relock(&f.shared.state).notifications[0].dismissed);

    f.control(Control::Revoke { id: device }).unwrap();
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    assert!(
        !relay.conns[phone.conn].open,
        "the relay closed the revoked socket"
    );
    assert_eq!(relay.devices.devices.len(), 0);
    assert!(relay.connect_device(&key).is_none());
}

#[test]
fn a_revoked_device_request_is_dropped_and_the_peer_is_not_reinserted() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    phone.messages(&mut relay);
    // Remove the device from the shared store without running the device-list tick.
    relock(&f.shared.remote_relay.store)
        .revoke(&device)
        .unwrap();
    let c = ctx(&f, &host, 0);
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "hidden".into(),
    };
    assert_eq!(
        phone
            .ask(&mut relay, (&mut engine, &c), reply.clone())
            .len(),
        0
    );
    // The dropped session is not reinserted: an encrypted request is not a handshake.
    assert_eq!(phone.ask(&mut relay, (&mut engine, &c), reply).len(), 0);
    assert_eq!(f.typed().len(), 0);
    let peek = PhoneOp::Peek {
        notice: "n1".into(),
    };
    assert_eq!(phone.ask(&mut relay, (&mut engine, &c), peek).len(), 0);
}

#[test]
fn a_failed_pairing_handshake_leaves_the_slot_free_for_a_valid_phone() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let c = ctx(&f, &host, 0);
    relay.daemon_connects();
    relay.pump(&mut engine, &c);
    let url = f.control(Control::Pair).unwrap().pairing_url.unwrap();
    let qr = PairingUrl::parse(url.expose()).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(relay.slot.is_open());

    let conn = relay.connect_pairing(&qr.secret.token().unwrap()).unwrap();
    // A malformed first frame from the pairing peer must not keep run.peer set.
    relay.phone_sends(conn, vec![1, 2, 3]);
    relay.pump(&mut engine, &c);

    let key = LocalSigner::generate();
    let (mut start, msg1) =
        terminator_relay_proto::session::PhoneHandshake::start(relay.room()).unwrap();
    relay.phone_sends(conn, msg1);
    relay.pump(&mut engine, &c);
    let msg2 = relay
        .phone_takes(conn)
        .pop()
        .expect("the pairing slot is still open after a bad frame");
    let fingerprint = keys::fingerprint(&identity.public_key);
    start.read_message2(&msg2, &fingerprint).unwrap();
    let proof = PairingProof {
        secret: &qr.secret,
        device_name: "iPhone",
    };
    let (_transport, msg3) = start.finish(&key, Some(proof)).unwrap();
    relay.phone_sends(conn, msg3);
    relay.pump(&mut engine, &c);
    assert!(matches!(f.pairing(), Pairing::Confirm { .. }));
}

#[test]
fn approve_codes_are_internal_and_end_after_three_wrong_tries() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let c = ctx(&f, &host, 0);
    relay.daemon_connects();
    relay.pump(&mut engine, &c);
    let url = f.control(Control::Pair).unwrap().pairing_url.unwrap();
    let qr = PairingUrl::parse(url.expose()).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    let conn = relay.connect_pairing(&qr.secret.token().unwrap()).unwrap();
    let key = LocalSigner::generate();
    let proof = PairingProof {
        secret: &qr.secret,
        device_name: "iPhone",
    };
    let phone = handshake(&mut relay, (&mut engine, &c), (conn, &key), Some(proof)).unwrap();
    let confirm = f.pairing();
    assert!(matches!(confirm, Pairing::Confirm { .. }));
    let json = serde_json::to_value(&confirm).unwrap();
    assert!(json.get("Confirm").and_then(|v| v.get("sas")).is_none());
    let wrong = if phone.sas == "000000" {
        "111111"
    } else {
        "000000"
    };
    // The hook/status has no code; only the phone knows the code.
    assert_eq!(phone.sas.len(), 6);
    for attempt in 0..3 {
        assert!(f.control(Control::Approve { code: wrong.into() }).is_err());
        engine.tick(&c);
        relay.pump(&mut engine, &c);
        if attempt < 2 {
            assert!(matches!(f.pairing(), Pairing::Confirm { .. }));
        }
    }
    assert!(matches!(f.pairing(), Pairing::Failed { .. }));
    assert!(!relay.slot.is_open());
    assert_eq!(relay.devices.devices.len(), 0);
}

#[test]
fn old_unsigned_permission_answers_are_not_advertised_or_offered() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let caller = ops::Caller::named("");
    let list = ops::answer(&host, (1, PhoneOp::List), (false, false), &caller);
    let caps = list.capabilities.unwrap();
    assert!(caps.iter().any(|c| c == "permission-reply-v2"));
    assert!(!caps.iter().any(|c| c == "permission-reply-v1"));
    let unsigned = br#"{"id":1,"op":"allow","notice":"n1","event_seq":1}"#;
    assert!(terminator_relay_proto::app::PhoneRequest::decode(unsigned).is_err());
}

#[test]
fn notice_operations_have_budgets_and_audit_only_counts() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    // Peek needs notice text on: the computer setting and the context.
    relock(&f.shared.state).settings.remote_relay = Options {
        include_text: true,
        ..options()
    };
    let mut c = ctx(&f, &host, 0);
    c.include_text = true;
    let response = |msgs: Vec<DaemonMessage>| {
        msgs.into_iter().find_map(|m| match m {
            DaemonMessage::Response(r) => Some(r),
            DaemonMessage::Event(_) => None,
        })
    };
    let reply = PhoneOp::Reply {
        notice: "n1".into(),
        state: "waiting_input".into(),
        text: "secret-reply-text".into(),
    };
    assert!(
        phone.ask(&mut relay, (&mut engine, &c), reply).is_empty(),
        "reply is deferred"
    );
    let answer = wait_response(&mut phone, &mut relay, &mut engine, &c);
    assert!(answer.ok, "{answer:?}");
    let peek = PhoneOp::Peek {
        notice: "n1".into(),
    };
    let answer = response(phone.ask(&mut relay, (&mut engine, &c), peek.clone())).unwrap();
    assert!(answer.ok);
    let log = std::fs::read_to_string(f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(log.contains("\"reply\"") && log.contains("\"peek\"") && log.contains("n1"));
    assert!(log.contains("bytes"));
    assert!(!log.contains("secret-reply-text"), "{log}");
    assert!(!log.contains("screen of the agent"), "{log}");

    for _ in 0..12 {
        let answer = response(phone.ask(&mut relay, (&mut engine, &c), PhoneOp::List)).unwrap();
        assert!(answer.ok, "{answer:?}");
    }
    let limited = response(phone.ask(&mut relay, (&mut engine, &c), PhoneOp::List)).unwrap();
    assert_eq!(limited.error.as_deref(), Some(error_code::LIMIT));
    // The same device gets the same error on Peek spam later in the window.
    for _ in 0..12 {
        let _ = phone.ask(&mut relay, (&mut engine, &c), peek.clone());
    }
    let limited = response(phone.ask(&mut relay, (&mut engine, &c), peek)).unwrap();
    assert_eq!(limited.error.as_deref(), Some(error_code::LIMIT));
}

#[test]
fn push_bursts_stay_under_the_relay_control_budget_and_keep_priority_frames() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let token = PhoneOp::Apns {
        token: "aabbcc".into(),
    };
    phone.ask(&mut relay, (&mut engine, &ctx(&f, &host, 0)), token);
    for n in 0..60 {
        let template = relock(&f.shared.state).notifications[0].clone();
        relock(&f.shared.state).notifications.push(Notification {
            id: format!("burst-{n}"),
            created: 10 + n,
            ..template
        });
        let tick = ctx(&f, &host, 1_000 + n * 1_000);
        engine.tick(&tick);
        relay.pump(&mut engine, &tick);
    }
    assert!(
        relay.pushes.len() <= 45,
        "push control frames must leave headroom: {}",
        relay.pushes.len()
    );
    assert_ne!(relay.pushes.len(), 0);
    // Device-list and pairing frames still go out after the push budget is spent.
    let _ = f.control(Control::Pair).unwrap();
    let tick = ctx(&f, &host, 70_000);
    engine.tick(&tick);
    relay.pump(&mut engine, &tick);
    assert!(relay.slot.is_open());
}

#[test]
fn stored_device_names_are_sanitized_on_load_and_secrets_are_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let phone = LocalSigner::generate();
    let public_key = phone.public_key_bytes();
    let id = keys::device_id(&public_key).unwrap();
    let json = serde_json::json!({
        "version": 1,
        "devices": [{
            "id": id,
            "pub": keys::b64(&public_key),
            "name": "My\u{202e}iPhone\u{2066}",
            "created": 5,
            "push_key": "c2VjcmV0cHVzaGtleQ",
            "apns_token": "aabb"
        }]
    });
    std::fs::write(
        dir.path().join("relay-devices.json"),
        serde_json::to_vec(&json).unwrap(),
    )
    .unwrap();
    let mut store = Store::load(dir.path());
    let device = store.find(&id).unwrap();
    assert_eq!(device.name, "MyiPhone");
    let debug = format!("{device:?}");
    assert!(!debug.contains("c2VjcmV0cHVzaGtleQ"), "{debug}");
    assert!(!debug.contains("aabb"), "{debug}");
    // The loaded, cleaned device list validates against the signed schema.
    let list = store.list();
    list.validate().unwrap();
    store.set_apns(&id, "ccdd").unwrap();
    drop(store);
    let reloaded = Store::load(dir.path());
    assert_eq!(reloaded.find(&id).unwrap().name, "MyiPhone");
}

#[test]
fn critical_control_frames_wait_for_budget_and_are_retried() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    phone.messages(&mut relay);
    let c = ctx(&f, &host, 0);
    engine.exhaust_control_budget_for_test();
    f.control(Control::Revoke { id: device.clone() }).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(
        relay.devices.devices.iter().any(|d| d.id == device),
        "a refused device list frame is not lost"
    );
    let _ = f.control(Control::Pair).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(!relay.slot.is_open(), "pairing waits for control budget");
    engine.release_control_budget_for_test();
    let later = ctx(&f, &host, 10);
    engine.tick(&later);
    relay.pump(&mut engine, &later);
    assert!(relay.slot.is_open(), "the queued pairing slot is retried");
    assert!(
        relay.devices.devices.iter().all(|d| d.id != device),
        "the queued device list is retried"
    );
    // The versioned close frame is also retried after budget exhaustion.
    engine.exhaust_control_budget_for_test();
    f.control(Control::Cancel).unwrap();
    engine.tick(&later);
    relay.pump(&mut engine, &later);
    assert!(relay.slot.is_open());
    engine.release_control_budget_for_test();
    engine.tick(&later);
    relay.pump(&mut engine, &later);
    assert!(!relay.slot.is_open(), "the queued close is retried");
}

#[test]
fn an_old_relay_gets_a_legacy_empty_pairing_close() {
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    relay.versioned_pairing = false;
    let key = LocalSigner::generate();
    let mut phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    phone.messages(&mut relay);
    let closed = relay.last_pairing.clone().expect("a pairing frame");
    assert!(!closed.is_open());
    assert_eq!(closed.version, None, "old relay close is plain {{}}");
    let _ = f.control(Control::Pair).unwrap();
    let c = ctx(&f, &host, 0);
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(relay.slot.is_open());
    f.control(Control::Cancel).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    let closed = relay.last_pairing.clone().expect("a close frame");
    assert!(!closed.is_open());
    assert_eq!(closed.version, None);
    assert!(!relay.slot.is_open());
}

#[test]
fn remote_input_state_check_uses_the_root_agent_not_a_subagent() {
    let f = fixture();
    let runtime = f.shared.runtime("s1").unwrap();
    let root = relock(&f.shared.state).agents[0].clone();
    assert_eq!(root.state, AgentState::WaitingInput);
    let mut child = root.clone();
    child.invocation_id = "a1:sub:1".into();
    child.parent_invocation_id = Some(root.invocation_id.clone());
    child.state = AgentState::Running;
    child.updated = root.updated.saturating_add(10);
    relock(&f.shared.state).agents.push(child.clone());
    assert!(
        f.shared
            .forward_remote_input(&runtime, b"a", Some(("s1", AgentState::WaitingInput)),)
            .unwrap()
    );
    assert_eq!(f.wait_typed(1), b"a");

    {
        let mut state = relock(&f.shared.state);
        let running = state
            .agents
            .iter_mut()
            .find(|a| a.invocation_id == root.invocation_id)
            .unwrap();
        running.state = AgentState::Running;
        running.updated = root.updated.saturating_add(20);
        let child = state
            .agents
            .iter_mut()
            .find(|a| a.invocation_id == child.invocation_id)
            .unwrap();
        child.state = AgentState::WaitingInput;
        child.updated = root.updated.saturating_add(30);
    }
    assert!(
        !f.shared
            .forward_remote_input(&runtime, b"b", Some(("s1", AgentState::WaitingInput)),)
            .unwrap()
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(f.typed(), b"a");
}

#[test]
fn a_pairing_version_save_failure_does_not_advance_memory() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::load(dir.path());
    store.set_pairing_version(1).unwrap();
    let file = dir.path().join("relay-devices.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(store.set_pairing_version(2).is_err());
    assert_eq!(store.pairing_version(), 1);
    std::fs::remove_dir(&file).unwrap();
    store.set_pairing_version(2).unwrap();
    assert_eq!(store.pairing_version(), 2);
    assert_eq!(Store::load(dir.path()).pairing_version(), 2);
}

#[cfg(unix)]
#[test]
fn a_failed_pairing_version_save_retries_without_reusing_a_version() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let c = ctx(&f, &host, 0);
    relay.daemon_connects();
    relay.pump(&mut engine, &c);
    assert_eq!(relock(&f.shared.remote_relay.store).pairing_version(), 1);
    let data = f.shared.paths.data.clone();
    let mode = std::fs::metadata(&data).unwrap().permissions().mode();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o500)).unwrap();
    let _ = f.control(Control::Pair).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(!relay.slot.is_open(), "save failure blocks the frame");
    assert_eq!(
        relay.last_pairing.as_ref().and_then(|slot| slot.version),
        Some(1),
        "no pairing frame was sent"
    );
    assert_eq!(relock(&f.shared.remote_relay.store).pairing_version(), 1);
    assert!(
        f.shared
            .remote_relay
            .status()
            .error
            .as_deref()
            .is_some_and(|error| error.contains("version")),
        "{:?}",
        f.shared.remote_relay.status().error
    );
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(mode)).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(relay.slot.is_open(), "the pairing frame retries");
    assert_eq!(
        relay.last_pairing.as_ref().and_then(|slot| slot.version),
        Some(2)
    );
    assert_eq!(relock(&f.shared.remote_relay.store).pairing_version(), 2);
    f.control(Control::Cancel).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert_eq!(
        relay.last_pairing.as_ref().and_then(|slot| slot.version),
        Some(3),
        "the close uses the next version"
    );
    let _ = f.control(Control::Pair).unwrap();
    engine.tick(&c);
    relay.pump(&mut engine, &c);
    assert!(relay.slot.is_open());
    assert_eq!(
        relay.last_pairing.as_ref().and_then(|slot| slot.version),
        Some(4),
        "a later frame never reuses an earlier version"
    );
}
