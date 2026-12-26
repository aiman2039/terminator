//! Phone gateway across daemon generations: the active generation holds the
//! relay socket and routes old sessions, notices and streams to their owner.
use crate::relay::gateway::{self, NoticeCaller};
use crate::relay::ops::{self, Host, SharedHost};
use crate::relay::socket;
use crate::remote_reply::tests::{Capture, runtime, seed};
use crate::server::{Shared, relock};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use terminator_core::generations::Catalog;
use terminator_core::remote_relay::GatewayReply;
use terminator_core::remote_relay::Scope;
use terminator_core::{AgentState, HookEvent, PROTOCOL_VERSION, Paths, State};
use terminator_core::{Envelope, read_frame, write_frame};
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{PermissionAuth, PhoneOp, Response as PhoneResponse, error_code};
use terminator_relay_proto::control::DeviceEntry;
use terminator_relay_proto::keys;
use terminator_relay_proto::session::MAX_PLAINTEXT;
use terminator_relay_proto::term::binary::{self, Input, Kind, Output};
use terminator_relay_proto::term::{Mode, OpenAuth};

const H: [u8; 32] = [0x55; 32];

struct Generation {
    shared: Arc<Shared>,
    typed: Capture,
}

fn build_shared(
    root: &Paths,
    generation: &str,
    auth: &str,
    seed_state: impl FnOnce(&mut State, &Paths),
) -> Generation {
    let paths = Paths {
        data: root.data.join("generations").join(generation),
        runtime: root.runtime.join(generation.get(..8).unwrap_or(generation)),
    };
    paths.init().unwrap();
    terminator_core::atomic_write(&paths.auth(), auth.as_bytes()).unwrap();
    let helper =
        crate::helper::Helper::stage(&crate::helper::fixture_source(), &paths.data).unwrap();
    let (mut store, mut state) = crate::storage::Store::open(&paths).unwrap();
    state.generation = generation.to_owned();
    store.bind_owner(generation.to_owned());
    seed_state(&mut state, &paths);
    state.settings.remote_relay = terminator_core::remote_relay::Options {
        enabled: true,
        relay_url: "wss://relay.test".into(),
        include_text: true,
        terminal: true,
    };
    store.save(&state).unwrap();
    let shared = crate::startup::start_shared(crate::startup::StartInput {
        helper,
        catalog_paths: Some(root.clone()),
        store,
        state,
        paths,
        auth: auth.to_owned(),
    })
    .shared;
    let typed = Capture::default();
    relock(&shared.sessions).insert("s1".into(), runtime(&typed));
    Generation { shared, typed }
}

struct Fixture {
    _dir: tempfile::TempDir,
    old: Generation,
    active: Generation,
    stop: Arc<AtomicBool>,
    server: Option<std::thread::JoinHandle<()>>,
    device: String,
    signer: LocalSigner,
    room: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
    }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = Paths::at(dir.path().join("root"));
    root.init().unwrap();
    terminator_core::generations::migrate_idle(&root).unwrap();
    let old_id = "old-generation-0001";
    let active_id = "active-generation-0002";
    let now = terminator_core::PROTOCOL_VERSION;
    let old_generation = terminator_core::generations::Generation {
        id: old_id.into(),
        data: root.data.join("generations").join(old_id),
        runtime: root.runtime.join("old-gene"),
        version: "1".into(),
        build: "fixture".into(),
        protocol: now,
        catalog: terminator_core::generations::CATALOG_VERSION,
        status: terminator_core::generations::Status::Prepared,
        pid: None,
    };
    let active_generation = terminator_core::generations::Generation {
        id: active_id.into(),
        data: root.data.join("generations").join(active_id),
        runtime: root.runtime.join("active-g"),
        version: "1".into(),
        build: "fixture".into(),
        protocol: now,
        catalog: terminator_core::generations::CATALOG_VERSION,
        status: terminator_core::generations::Status::Prepared,
        pid: None,
    };
    let mut catalog = Catalog::open(&root).unwrap();
    catalog.register(&old_generation).unwrap();
    catalog.activate(old_id).unwrap();
    let old = build_shared(&root, old_id, "old-auth", |state, _| {
        seed(state, true);
    });
    catalog.register(&active_generation).unwrap();
    catalog.activate(active_id).unwrap();
    let active = build_shared(&root, active_id, "active-auth", |state, _| {
        state.projects.push(terminator_core::Project {
            id: "p1".into(),
            name: "proj".into(),
            path: "/tmp".into(),
            layout: serde_json::Value::Null,
        });
    });

    let listener = crate::transport::Listener::bind_ipc(&old.shared.paths.socket()).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let served = Arc::clone(&old.shared);
    let server = std::thread::spawn(move || {
        while !stopping.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let shared = Arc::clone(&served);
                    std::thread::spawn(move || {
                        let _ = crate::server::serve(stream, shared);
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let signer = LocalSigner::generate();
    let device = keys::device_id(&signer.public_key_bytes()).unwrap();
    let entry = DeviceEntry::new(&signer.public_key_bytes(), "Test iPhone").unwrap();
    let mut store = relock(&active.shared.remote_relay.store);
    store.add(entry, 1, &[7; 32]).unwrap();
    store.set_scope(&device, Scope::Control).unwrap();
    drop(store);
    let room = active
        .shared
        .remote_relay
        .identity()
        .unwrap()
        .room_id
        .clone();

    Fixture {
        _dir: dir,
        old,
        active,
        stop,
        server: Some(server),
        device,
        signer,
        room,
    }
}

#[test]
fn combined_hosts_info_is_sanitized_capped_and_fits_one_frame() {
    let f = fixture();
    let base = relock(&f.old.shared.state).sessions[0].clone();
    for generation in [&f.old, &f.active] {
        let mut state = relock(&generation.shared.state);
        state.projects[0].name = format!("bad\u{202E}\u{2028}\n{}", "x".repeat(500));
        let generation_id = state.generation.clone();
        for index in 0..200 {
            let mut session = base.clone();
            session.id = format!("{generation_id}-s{index}");
            session.label = format!("\u{202E}label{index}\u{2028}{}", "y".repeat(400));
            state.sessions.push(session);
        }
    }
    let active = &f.active.shared;
    let caller = crate::relay::terminal::Caller {
        peer: keys::unb64_array::<16>(&f.device).unwrap(),
        device: &f.device,
        h: b"fixture-handshake",
    };
    let reply = gateway::terminal_op(
        active,
        caller,
        (false, true, &f.room, 1),
        (90, PhoneOp::HostsInfo),
    )
    .unwrap();
    let response = reply.response.unwrap();
    let bytes = serde_json::to_vec(&response).unwrap();
    assert!(bytes.len() <= MAX_PLAINTEXT, "{} bytes", bytes.len());
    let hosts = response.hosts.unwrap();
    assert!(hosts.projects.len() <= 64);
    assert!(hosts.sessions.len() <= 128);
    for project in &hosts.projects {
        assert!(
            !project
                .name
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{202E}' | '\u{2028}'))
        );
    }
    for session in &hosts.sessions {
        assert!(
            !session
                .label
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{202E}' | '\u{2028}'))
        );
    }
}

#[test]
fn the_gateway_routes_notices_streams_and_input_to_the_old_owner() {
    let f = fixture();
    let active = &f.active.shared;
    let host = SharedHost(Arc::clone(active));
    let items = host.notices(true, false, None);
    assert!(items.iter().any(|item| item.id == "n1"), "{items:?}");

    let reply = gateway::notice_op(
        active,
        "n1",
        PhoneOp::Reply {
            notice: "n1".into(),
            state: "waiting_input".into(),
            text: "yes".into(),
        },
        Some(NoticeCaller {
            peer: keys::unb64_array::<16>(&f.device).unwrap(),
            device: &f.device,
            h: &H,
            room: &f.room,
            name: "Test iPhone",
            request: 0,
        }),
    )
    .unwrap();
    assert!(reply.ok, "{reply:?}");
    let deadline = Instant::now() + Duration::from_secs(3);
    while f.old.typed.0.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(f.old.typed.0.lock().unwrap().as_slice(), b"yes");

    let caller = crate::relay::terminal::Caller {
        peer: keys::unb64_array::<16>(&f.device).unwrap(),
        device: &f.device,
        h: &H,
    };
    let auth = OpenAuth {
        kind: "term",
        session: "s1",
        mode: Mode::Control,
        open_ctr: 1,
    };
    let sig = auth.sign(&f.signer, &f.room, &H).unwrap();
    let reply = gateway::terminal_op(
        active,
        caller,
        (false, true, &f.room, 1),
        (
            11,
            PhoneOp::TermOpen {
                session: "s1".into(),
                mode: Mode::Control,
                take: false,
                auth: sig,
                open_ctr: 1,
            },
        ),
    )
    .unwrap();
    let response = reply.response.clone().unwrap();
    assert!(response.ok, "{response:?}");
    let stream = response.opened.clone().unwrap().stream;
    let snapshot: Vec<u8> = reply
        .out
        .iter()
        .filter_map(|item| {
            if binary::kind(&item.plain) != Kind::Output {
                return None;
            }
            Output::decode(&item.plain).ok().map(|o| o.bytes)
        })
        .flatten()
        .collect();
    assert!(
        String::from_utf8_lossy(&snapshot).contains("screen of the agent"),
        "old owner snapshot missing"
    );

    let input = Input {
        stream,
        seq: 1,
        bytes: b"old-key".to_vec(),
    }
    .encode()
    .unwrap();
    let _ = gateway::input(active, caller, (false, true, &f.room, 1), &input);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !f
        .old
        .typed
        .0
        .lock()
        .unwrap()
        .windows(7)
        .any(|w| w == b"old-key")
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        f.old
            .typed
            .0
            .lock()
            .unwrap()
            .windows(7)
            .any(|w| w == b"old-key")
    );

    let hosts = gateway::terminal_op(
        active,
        caller,
        (false, true, &f.room, 1),
        (12, PhoneOp::HostsInfo),
    )
    .unwrap();
    let hosts = hosts.response.unwrap().hosts.unwrap();
    assert!(hosts.sessions.iter().any(|s| s.id == "s1"));
    assert_ne!(hosts.projects.len(), 0);

    let closed = gateway::terminal_op(
        active,
        caller,
        (false, true, &f.room, 1),
        (13, PhoneOp::TermClose { stream }),
    )
    .unwrap();
    assert!(closed.response.unwrap().ok);
}

fn open_old_stream(f: &Fixture) -> u32 {
    let caller = crate::relay::terminal::Caller {
        peer: keys::unb64_array::<16>(&f.device).unwrap(),
        device: &f.device,
        h: &H,
    };
    let auth = OpenAuth {
        kind: "term",
        session: "s1",
        mode: Mode::Control,
        open_ctr: 1,
    };
    let sig = auth.sign(&f.signer, &f.room, &H).unwrap();
    let reply = gateway::terminal_op(
        &f.active.shared,
        caller,
        (false, true, &f.room, 1),
        (
            21,
            PhoneOp::TermOpen {
                session: "s1".into(),
                mode: Mode::Control,
                take: false,
                auth: sig,
                open_ctr: 1,
            },
        ),
    )
    .unwrap();
    let response = reply.response.unwrap();
    assert!(response.ok);
    response.opened.unwrap().stream
}

#[test]
fn relay_turn_off_clears_streams_of_draining_generations() {
    let f = fixture();
    let active = &f.active.shared;
    open_old_stream(&f);
    gateway::tick(active, (false, true, &f.room, 1));
    assert_eq!(f.old.shared.remote_relay.status().attached.len(), 1);
    socket::cleanup_streams(active);
    assert!(
        f.old.shared.remote_relay.status().attached.is_empty(),
        "AllGone publishes cleared attachments without another tick"
    );
}

#[test]
fn draining_generation_relay_loss_publishes_cleared_attachments() {
    let f = fixture();
    let active = &f.active.shared;
    open_old_stream(&f);
    gateway::tick(active, (false, true, &f.room, 1));
    assert_eq!(f.old.shared.remote_relay.status().attached.len(), 1);
    assert_ne!(relock(&f.old.shared.state).phone_attachments.len(), 0);
    socket::cleanup_streams(&f.old.shared);
    assert_eq!(f.old.shared.remote_relay.status().attached.len(), 0);
    assert_eq!(relock(&f.old.shared.state).phone_attachments.len(), 0);
}

#[test]
fn only_the_catalog_owner_may_hold_the_relay_room() {
    let f = fixture();
    assert!(socket::catalog_owner(&f.active.shared));
    assert!(!socket::catalog_owner(&f.old.shared));
}

#[test]
fn review_routes_to_the_generation_that_owns_the_project() {
    use std::process::Command;
    let f = fixture();
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "Fixture"]);
    std::fs::write(dir.path().join("a.txt"), "old owner\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    relock(&f.active.shared.state)
        .projects
        .retain(|project| project.id != "p1");
    if let Some(project) = relock(&f.old.shared.state)
        .projects
        .iter_mut()
        .find(|project| project.id == "p1")
    {
        project.path = dir.path().to_path_buf();
    }
    let entry = DeviceEntry::new(&f.signer.public_key_bytes(), "Test iPhone").unwrap();
    {
        let mut store = relock(&f.old.shared.remote_relay.store);
        if store.find(&f.device).is_none() {
            store.add(entry, 1, &[7; 32]).unwrap();
        }
        store.set_scope(&f.device, Scope::Control).unwrap();
    }
    let caller = crate::relay::terminal::Caller {
        peer: keys::unb64_array::<16>(&f.device).unwrap(),
        device: &f.device,
        h: &H,
    };
    let reply = gateway::terminal_op(
        &f.active.shared,
        caller,
        (false, true, &f.room, 1),
        (
            31,
            PhoneOp::ReviewSummary {
                project: "p1".into(),
            },
        ),
    )
    .unwrap();
    let response = reply.response.unwrap();
    assert!(response.ok, "{response:?}");
    assert!(
        response.review.is_some(),
        "review did not route to old owner"
    );
}

#[test]
fn older_generation_without_has_project_answers_unsupported() {
    let mut f = fixture();
    relock(&f.active.shared.state)
        .projects
        .retain(|project| project.id != "p1");
    f.stop.store(true, Ordering::Release);
    if let Some(server) = f.server.take() {
        let _ = server.join();
    }
    let caller = crate::relay::terminal::Caller {
        peer: keys::unb64_array::<16>(&f.device).unwrap(),
        device: &f.device,
        h: &H,
    };
    let reply = gateway::terminal_op(
        &f.active.shared,
        caller,
        (false, true, &f.room, 1),
        (
            41,
            PhoneOp::ReviewSummary {
                project: "p1".into(),
            },
        ),
    )
    .unwrap();
    let response = reply.response.unwrap();
    assert_eq!(response.error.as_deref(), Some("unsupported"));
    assert!(response.review.is_none());
    assert!(
        f.active
            .shared
            .remote_relay
            .status()
            .activity
            .iter()
            .any(|entry| entry.event == "refused" && entry.detail == "unsupported")
    );
}

fn target_job(
    shared: &Arc<Shared>,
    device: &str,
    id: u64,
    now_ms: u64,
) -> crate::relay::review::worker::Job {
    crate::relay::review::worker::Job {
        shared: Arc::downgrade(shared),
        peer: keys::unb64_array::<16>(device).unwrap(),
        device: device.to_owned(),
        h: H.to_vec(),
        include_text: false,
        terminal: true,
        cross_generation: true,
        room: "room".into(),
        now_ms,
        deadline_ms: crate::relay::review::worker::deadline_from(now_ms),
        id,
        op: PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

#[test]
fn cancel_device_gateway_op_cancels_a_late_target_job() {
    let f = fixture();
    let now = crate::relay::now_ms();
    let job = target_job(&f.old.shared, &f.device, 77, now.saturating_sub(1_000));
    gateway::cancel_device_reviews(&f.active.shared, &f.device);
    let response = f.old.shared.remote_relay.review.execute_sync(job);
    assert!(!response.ok);
    assert!(
        response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );
}

#[test]
fn review_cancel_gateway_op_is_tracked_for_a_late_target_job() {
    let f = fixture();
    let peer = keys::unb64_array::<16>(&f.device).unwrap();
    let now = crate::relay::now_ms();
    gateway::review_cancel(&f.active.shared, peer, &H, 88);
    let job = target_job(&f.old.shared, &f.device, 88, now);
    let response = f.old.shared.remote_relay.review.execute_sync(job);
    assert!(!response.ok);
    assert!(
        response
            .message
            .as_deref()
            .is_some_and(|m| m.contains("canceled"))
    );
}

#[test]
fn an_old_notice_answer_is_refused_after_the_owner_gate_refuses_it() {
    let f = fixture();
    let response = ops::answer(
        &SharedHost(Arc::clone(&f.active.shared)),
        (
            1,
            PhoneOp::Reply {
                notice: "n1".into(),
                state: "running".into(),
                text: "no".into(),
            },
        ),
        (false, false),
        &ops::Caller::named("Test iPhone"),
    );
    assert!(!response.ok);
    assert_eq!(f.old.typed.0.lock().unwrap().len(), 0);
}

#[test]
fn relay_gateway_intersects_target_policy_and_rejects_bad_callers() {
    use terminator_core::remote_relay::{GatewayCall, GatewayCaller, GatewayOp};
    use terminator_core::{Request, Response as CoreResponse};
    let f = fixture();
    let old = Arc::clone(&f.old.shared);
    let call = GatewayCall {
        caller: GatewayCaller {
            peer: keys::unb64_array::<16>(&f.device).unwrap(),
            device: f.device.clone(),
            h: H.to_vec(),
            name: "Forged Name".into(),
        },
        include_text: true,
        terminal: true,
        room: f.room.clone(),
        now_ms: crate::relay::now_ms(),
        deadline_ms: crate::relay::now_ms().saturating_add(60_000),
        preferred_stream: Some(0),
        op: GatewayOp::Phone {
            id: 1,
            op: PhoneOp::List,
        },
    };
    let first = old
        .handle(Request::RelayGateway(Box::new(call.clone())))
        .unwrap();
    let CoreResponse::RelayGateway(reply) = first else {
        panic!("expected RelayGateway reply");
    };
    let response = reply.response.unwrap();
    assert!(response.ok, "{response:?}");
    assert_eq!(
        response.items.unwrap()[0].text.as_deref(),
        Some("private question")
    );

    // The target generation's own include_text policy wins over the IPC payload.
    relock(&old.state).settings.remote_relay.include_text = false;
    let second = old
        .handle(Request::RelayGateway(Box::new(call.clone())))
        .unwrap();
    let CoreResponse::RelayGateway(reply) = second else {
        panic!("expected RelayGateway reply");
    };
    assert_eq!(reply.response.unwrap().items.unwrap()[0].text, None);

    // Untrusted room, caller identity and session hash are rejected.
    for bad in [
        GatewayCall {
            room: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            ..call.clone()
        },
        GatewayCall {
            caller: GatewayCaller {
                peer: [9; 16],
                ..call.caller.clone()
            },
            ..call.clone()
        },
        GatewayCall {
            caller: GatewayCaller {
                device: "unknown-device".into(),
                ..call.caller.clone()
            },
            ..call.clone()
        },
        GatewayCall {
            caller: GatewayCaller {
                h: vec![1, 2, 3],
                ..call.caller.clone()
            },
            ..call.clone()
        },
    ] {
        assert!(old.handle(Request::RelayGateway(Box::new(bad))).is_err());
    }

    // The target generation's local terminal switch is intersected as well.
    relock(&old.state).settings.remote_relay.terminal = false;
    let mut hosts = call.clone();
    hosts.terminal = true;
    hosts.op = GatewayOp::Phone {
        id: 2,
        op: PhoneOp::HostsInfo,
    };
    let reply = old.handle(Request::RelayGateway(Box::new(hosts))).unwrap();
    let CoreResponse::RelayGateway(reply) = reply else {
        panic!("expected RelayGateway reply");
    };
    assert_eq!(
        reply.response.unwrap().error.as_deref(),
        Some(terminator_relay_proto::term::error_code::FORBIDDEN)
    );
    // A forged caller name is replaced by the stored device name: List still
    // works after the intersection and the local policy stays authoritative.
    let third = old
        .handle(Request::RelayGateway(Box::new(call.clone())))
        .unwrap();
    let CoreResponse::RelayGateway(reply) = third else {
        panic!("expected RelayGateway reply");
    };
    assert!(reply.response.unwrap().ok);

    // The target generation's local relay enable switch is authoritative too:
    // an IPC caller cannot serve phone operations while the relay is off.
    relock(&old.state).settings.remote_relay.terminal = true;
    relock(&old.state).settings.remote_relay.enabled = false;
    let disabled = old
        .handle(Request::RelayGateway(Box::new(call.clone())))
        .unwrap();
    let CoreResponse::RelayGateway(reply) = disabled else {
        panic!("expected RelayGateway reply");
    };
    let response = reply.response.unwrap();
    assert_eq!(
        response.error.as_deref(),
        Some(terminator_relay_proto::term::error_code::FORBIDDEN)
    );
    assert!(response.items.is_none());
    let direct = crate::relay::bridge::handle(&old, call.clone()).unwrap();
    assert_eq!(
        direct.response.unwrap().error.as_deref(),
        Some(terminator_relay_proto::term::error_code::FORBIDDEN),
        "direct local bridge path applies the same gate"
    );
    relock(&old.state).settings.remote_relay.enabled = true;
}

#[test]
fn disabled_local_relay_gate_allows_cleanup_operations() {
    use terminator_core::remote_relay::{GatewayCall, GatewayCaller, GatewayOp};
    let f = fixture();
    open_old_stream(&f);
    gateway::tick(&f.active.shared, (false, true, &f.room, 1));
    assert_eq!(f.old.shared.remote_relay.status().attached.len(), 1);
    relock(&f.old.shared.state).settings.remote_relay.enabled = false;
    let call = |op: GatewayOp| GatewayCall {
        caller: GatewayCaller::default(),
        include_text: true,
        terminal: true,
        room: f.room.clone(),
        now_ms: crate::relay::now_ms(),
        deadline_ms: 0,
        preferred_stream: None,
        op,
    };
    let phone = crate::relay::bridge::handle(
        &f.old.shared,
        call(GatewayOp::Phone {
            id: 7,
            op: PhoneOp::List,
        }),
    )
    .unwrap();
    assert_eq!(
        phone.response.unwrap().error.as_deref(),
        Some(terminator_relay_proto::term::error_code::FORBIDDEN)
    );
    let input =
        crate::relay::bridge::handle(&f.old.shared, call(GatewayOp::Input { plain: vec![1; 17] }))
            .unwrap();
    assert_eq!(input.out.len(), 0);
    let stop = crate::relay::bridge::handle(&f.old.shared, call(GatewayOp::Stop { device: None }))
        .unwrap();
    assert!(stop.response.is_none());
    assert!(
        relock(&f.old.shared.remote_relay.hub)
            .stream_ids()
            .is_empty(),
        "Stop still clears streams when the local relay switch is off"
    );

    let f = fixture();
    open_old_stream(&f);
    gateway::tick(&f.active.shared, (false, true, &f.room, 1));
    assert_eq!(f.old.shared.remote_relay.status().attached.len(), 1);
    relock(&f.old.shared.state).settings.remote_relay.enabled = false;
    let all_gone = crate::relay::bridge::handle(
        &f.old.shared,
        GatewayCall {
            caller: GatewayCaller::default(),
            include_text: false,
            terminal: false,
            room: f.room.clone(),
            now_ms: crate::relay::now_ms(),
            deadline_ms: 0,
            preferred_stream: None,
            op: GatewayOp::AllGone,
        },
    )
    .unwrap();
    assert!(all_gone.response.is_none());
    assert!(
        f.old.shared.remote_relay.status().attached.is_empty(),
        "AllGone still clears streams when the local relay switch is off"
    );
}

#[test]
fn local_relay_gate_intersects_settings_and_policy() {
    use crate::relay::bridge::{LocalGate, local_gate_for};
    use terminator_core::policy::{EffectivePolicy, Policy};
    use terminator_core::remote_relay::Options;
    let options = Options {
        enabled: true,
        relay_url: "wss://relay.test".into(),
        include_text: true,
        terminal: true,
    };
    assert_eq!(
        local_gate_for(&options, &EffectivePolicy::default()),
        LocalGate {
            enabled: true,
            include_text: true,
            terminal: true,
        }
    );
    let mut off = options.clone();
    off.enabled = false;
    assert_eq!(
        local_gate_for(&off, &EffectivePolicy::default()),
        LocalGate {
            enabled: false,
            include_text: false,
            terminal: false,
        }
    );
    let restricted = EffectivePolicy {
        policy: Policy::parse("version = 1\ndisable_terminal = true\ndisable_notice_text = true\n")
            .unwrap(),
        source: None,
        error: None,
    };
    assert_eq!(
        local_gate_for(&options, &restricted),
        LocalGate {
            enabled: true,
            include_text: false,
            terminal: false,
        }
    );
    let relay_off = EffectivePolicy {
        policy: Policy::parse("version = 1\n[relay]\ndisabled = true\n").unwrap(),
        source: None,
        error: None,
    };
    assert!(!local_gate_for(&options, &relay_off).enabled);
    let failed = EffectivePolicy {
        policy: Policy::restrictive(),
        source: None,
        error: Some("bad policy".into()),
    };
    assert!(!local_gate_for(&options, &failed).enabled);
    let mut bad_url = options;
    bad_url.relay_url = "http://relay.test".into();
    assert!(!local_gate_for(&bad_url, &EffectivePolicy::default()).enabled);
}

#[test]
fn active_generation_refuses_a_forged_permission_answer_for_an_old_owner() {
    let f = fixture();
    let room = f.room.clone();
    let event = HookEvent {
        protocol_version: PROTOCOL_VERSION,
        event_id: "old-permission-1".into(),
        terminal_session_id: "s1".into(),
        agent_invocation_id: "old:run".into(),
        agent_kind: "claude".into(),
        provider_session_id: Some("old-provider".into()),
        state: AgentState::WaitingPermission,
        request_id: None,
        sequence: None,
        summary: "Needs permission".into(),
        details: String::new(),
        resume: None,
        process: None,
        usage: None,
        prompt: Some(terminator_core::remote_relay::PromptSignal::Open {
            key: "k1".into(),
            tool: "Bash".into(),
            summary: "cargo test".into(),
            truncated: Some(false),
            complete: true,
            details: Vec::new(),
        }),
        idle_reminder: false,
        parent_invocation_id: None,
        subagent_name: None,
        subagent_id: None,
        turn_id: None,
        question_resolved: false,
        notification_only: false,
        subagent_start: false,
    };
    f.old
        .shared
        .handle(terminator_core::Request::Hook(event))
        .unwrap();
    let host = SharedHost(Arc::clone(&f.active.shared));
    let item = host
        .notices(false, false, None)
        .into_iter()
        .find(|item| item.state == "waiting_permission")
        .expect("old owner permission notice");
    let prompt = item.permission.clone().unwrap();
    let entry = DeviceEntry::new(&f.signer.public_key_bytes(), "Test iPhone").unwrap();
    {
        let mut store = relock(&f.old.shared.remote_relay.store);
        if store.find(&f.device).is_none() {
            store.add(entry, 1, &[7; 32]).unwrap();
        }
    }
    let peer = keys::unb64_array::<16>(&f.device).unwrap();
    let caller = ops::Caller {
        peer,
        device: &f.device,
        name: "Test iPhone",
        h: &H,
        room: &room,
    };
    let allow = |auth: String| PhoneOp::Allow {
        notice: item.id.clone(),
        event_seq: prompt.event_seq,
        auth,
        details: String::new(),
    };
    let forged = ops::answer_from(
        &host,
        (9, allow("bm90LWEtc2ln".into())),
        (false, false),
        &caller,
    );
    assert_eq!(forged.error.as_deref(), Some(error_code::AUTH));
    std::thread::sleep(Duration::from_millis(50));
    assert!(f.old.typed.0.lock().unwrap().is_empty(), "nothing typed");

    let auth = PermissionAuth {
        notice: &item.id,
        event_seq: prompt.event_seq,
        allow: true,
    }
    .sign(&f.signer, &room, &H)
    .unwrap();
    let valid = ops::answer_from(&host, (10, allow(auth)), (false, false), &caller);
    assert!(valid.ok, "{valid:?}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.old.typed.0.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(f.old.typed.0.lock().unwrap().as_slice(), b"1");
}

#[test]
// sarah-allow(deep_function): one scenario covers every old-target refusal path
fn an_old_target_that_cannot_prove_v2_never_receives_allow() {
    let mut f = fixture();
    f.stop.store(true, Ordering::Release);
    if let Some(server) = f.server.take() {
        let _ = server.join();
    }
    let old_socket = f.old.shared.paths.socket();
    let listener = terminator_core::transport::Listener::bind_ipc(&old_socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let allows = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&allows);
    let server = std::thread::spawn(move || {
        while !stopping.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(1)))
                        .unwrap();
                    let Ok(envelope) = read_frame::<Envelope>(&mut stream) else {
                        continue;
                    };
                    let response = match envelope.request {
                        terminator_core::Request::RelayGateway(call) => {
                            let response = match call.op {
                                terminator_core::remote_relay::GatewayOp::Phone { op, .. } => {
                                    match op {
                                        PhoneOp::List => {
                                            let mut response = PhoneResponse::ok(0);
                                            response.capabilities =
                                                Some(vec!["permission-reply-v1".into()]);
                                            response
                                        }
                                        PhoneOp::Allow { .. } | PhoneOp::Deny { .. } => {
                                            count.fetch_add(1, Ordering::SeqCst);
                                            PhoneResponse::ok(0)
                                        }
                                        _ => PhoneResponse::ok(0),
                                    }
                                }
                                _ => PhoneResponse::error(0, "unsupported"),
                            };
                            terminator_core::Response::RelayGateway(Box::new(GatewayReply {
                                response: Some(response),
                                ..GatewayReply::default()
                            }))
                        }
                        _ => terminator_core::Response::Error("unsupported".into()),
                    };
                    let _ = write_frame(&mut stream, &response);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    let room = f.room.clone();
    let peer = keys::unb64_array::<16>(&f.device).unwrap();
    let caller = ops::Caller {
        peer,
        device: &f.device,
        name: "Test iPhone",
        h: &H,
        room: &room,
    };
    let auth = PermissionAuth {
        notice: "n1",
        event_seq: 1,
        allow: true,
    }
    .sign(&f.signer, &room, &H)
    .unwrap();
    let response = ops::answer_from(
        &SharedHost(Arc::clone(&f.active.shared)),
        (
            9,
            PhoneOp::Allow {
                notice: "n1".into(),
                event_seq: 1,
                auth,
                details: String::new(),
            },
        ),
        (false, false),
        &caller,
    );
    assert!(!response.ok, "{response:?}");
    assert_eq!(
        allows.load(Ordering::SeqCst),
        0,
        "an old target that cannot prove v2 never gets Allow"
    );
    stop.store(true, Ordering::Release);
    let _ = server.join();
}
