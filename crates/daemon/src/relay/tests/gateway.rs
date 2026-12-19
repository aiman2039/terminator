//! Phone gateway across daemon generations: the active generation holds the
//! relay socket and routes old sessions, notices and streams to their owner.
use crate::relay::gateway::{self, NoticeCaller};
use crate::relay::ops::{self, Host, SharedHost};
use crate::relay::socket;
use crate::remote_reply::tests::{Capture, runtime, seed};
use crate::server::{Shared, relock};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use terminator_core::generations::Catalog;
use terminator_core::remote_relay::Scope;
use terminator_core::{Paths, State};
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::PhoneOp;
use terminator_relay_proto::control::DeviceEntry;
use terminator_relay_proto::keys;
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
    let helper = crate::helper::Helper::stage(Path::new("/bin/sh"), &paths.data).unwrap();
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
    assert!(!hosts.projects.is_empty());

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
    assert!(!relock(&f.old.shared.state).phone_attachments.is_empty());
    socket::cleanup_streams(&f.old.shared);
    assert!(f.old.shared.remote_relay.status().attached.is_empty());
    assert!(relock(&f.old.shared.state).phone_attachments.is_empty());
}

#[test]
fn only_the_catalog_owner_may_hold_the_relay_room() {
    let f = fixture();
    assert!(socket::catalog_owner(&f.active.shared));
    assert!(!socket::catalog_owner(&f.old.shared));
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
    assert!(f.old.typed.0.lock().unwrap().is_empty());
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
    let third = old.handle(Request::RelayGateway(Box::new(call))).unwrap();
    let CoreResponse::RelayGateway(reply) = third else {
        panic!("expected RelayGateway reply");
    };
    assert!(reply.response.unwrap().ok);
}
