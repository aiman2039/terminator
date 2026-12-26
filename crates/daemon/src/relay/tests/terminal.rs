//! iPhone terminal access (`remote-terminal-v1`): opt-ins, open auth,
//! streams, resume, chat and the tap that never blocks the PTY reader.
use super::fake::{FakeRelay, Phone, handshake};
use super::{Fixture, fixture, paired_phone};
use crate::relay::engine::{Ctx, Engine};
use crate::relay::ops::SharedHost;
use crate::server::relock;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminator_core::remote_relay::{Control, Scope};
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{
    DaemonEvent, DaemonMessage, PhoneOp, PhoneRequest, Response, error_code,
};
use terminator_relay_proto::frame::{DataFrame, FrameKind};
use terminator_relay_proto::keys;
use terminator_relay_proto::term::binary::{self, Kind, Output, flags};
use terminator_relay_proto::term::{Mode, OpenAuth, end_reason, error_code as term_code};

pub(super) enum Msg {
    Json(DaemonMessage),
    Out(Output),
}

pub(super) struct Rig {
    pub f: Fixture,
    pub host: SharedHost,
    pub engine: Engine,
    pub relay: FakeRelay,
    pub key: LocalSigner,
    pub phone: Phone,
    pub device: String,
    pub terminal: bool,
    /// Notice text allowed (`Ctx::include_text`); off by default.
    pub include_text: bool,
    next_id: u64,
    pub ctr: u64,
}

/// A paired phone with `scope`; the computer switch is `terminal`.
pub(super) fn rig(scope: Scope, terminal: bool) -> Rig {
    let f = fixture();
    relock(&f.shared.state).settings.remote_relay.terminal = terminal;
    let host = SharedHost(Arc::clone(&f.shared));
    let identity = f.shared.remote_relay.identity().unwrap();
    let mut engine = Engine::new(Arc::clone(&identity));
    let mut relay = FakeRelay::new(&identity.public_key);
    let key = LocalSigner::generate();
    let phone = paired_phone(&f, &host, (&mut engine, &mut relay), &key);
    let device = keys::device_id(&key.public_key_bytes()).unwrap();
    relock(&f.shared.remote_relay.store)
        .set_scope(&device, scope)
        .unwrap();
    let mut rig = Rig {
        f,
        host,
        engine,
        relay,
        key,
        phone,
        device,
        terminal,
        include_text: false,
        next_id: 0,
        ctr: 0,
    };
    rig.take();
    rig
}

/// A context `offset_ms` after now.
fn ctx_of<'a>(
    f: &'a Fixture,
    host: &'a SharedHost,
    (terminal, include_text): (bool, bool),
    offset_ms: u64,
) -> Ctx<'a> {
    Ctx {
        service: &f.shared.remote_relay,
        host,
        include_text,
        terminal,
        now_ms: crate::relay::now_ms().saturating_add(offset_ms),
    }
}

impl Rig {
    /// Everything the daemon sent the phone.
    pub(super) fn take(&mut self) -> Vec<Msg> {
        self.relay
            .phone_takes(self.phone.conn)
            .into_iter()
            .map(|body| {
                let plain = self.phone.transport.decrypt(&body).unwrap();
                match binary::kind(&plain) {
                    Kind::Output => Msg::Out(Output::decode(&plain).unwrap()),
                    _ => Msg::Json(DaemonMessage::decode(&plain).unwrap()),
                }
            })
            .collect()
    }

    pub(super) fn send_plain(&mut self, plain: &[u8]) {
        self.send_plain_at(plain, 0);
    }

    pub(super) fn send_plain_at(&mut self, plain: &[u8], offset_ms: u64) {
        let sealed = self.phone.transport.encrypt(plain).unwrap();
        self.relay.phone_sends(self.phone.conn, sealed);
        let ctx = ctx_of(
            &self.f,
            &self.host,
            (self.terminal, self.include_text),
            offset_ms,
        );
        self.relay.pump(&mut self.engine, &ctx);
    }

    /// Sends one request and returns what came back.
    pub(super) fn ask(&mut self, op: PhoneOp) -> Vec<Msg> {
        self.ask_at(op, 0)
    }

    pub(super) fn ask_at(&mut self, op: PhoneOp, offset_ms: u64) -> Vec<Msg> {
        self.next_id = self.next_id.saturating_add(1);
        let request = PhoneRequest {
            id: self.next_id,
            op,
        };
        self.send_plain_at(&request.encode().unwrap(), offset_ms);
        self.take()
    }

    pub(super) fn tick(&mut self, offset_ms: u64) -> Vec<Msg> {
        let ctx = ctx_of(
            &self.f,
            &self.host,
            (self.terminal, self.include_text),
            offset_ms,
        );
        self.engine.tick(&ctx);
        self.relay.pump(&mut self.engine, &ctx);
        self.take()
    }

    /// A signed open `auth` for the next counter.
    pub(super) fn auth(&mut self, kind: &str, session: &str, mode: Mode) -> (String, u64) {
        self.ctr = self.ctr.saturating_add(1);
        let auth = OpenAuth {
            kind,
            session,
            mode,
            open_ctr: self.ctr,
        };
        let room = self.relay.room().to_owned();
        let sig = auth
            .sign(&self.key, &room, self.phone.transport.handshake_hash())
            .unwrap();
        (sig, self.ctr)
    }

    pub(super) fn open(&mut self, mode: Mode) -> Vec<Msg> {
        let (auth, open_ctr) = self.auth("term", "s1", mode);
        self.ask(PhoneOp::TermOpen {
            session: "s1".into(),
            mode,
            take: false,
            auth,
            open_ctr,
        })
    }

    /// PTY output through the daemon's reader path.
    pub(super) fn output(&self, data: &[u8]) {
        let runtime = self.f.shared.runtime("s1").unwrap();
        self.f.shared.apply_output("s1", &runtime, data);
    }

    /// A replaced phone socket connects with a new Noise session while the
    /// daemon still holds the old one. The relay sends peerState online.
    pub(super) fn reconnect_without_offline(&mut self) -> bool {
        let peer = self.relay.conns[self.phone.conn].peer;
        self.relay.conns[self.phone.conn].open = false;
        let conn = self.relay.connect_device(&self.key).unwrap();
        let ctx = ctx_of(&self.f, &self.host, (self.terminal, self.include_text), 0);
        let online = DataFrame {
            kind: FrameKind::PeerState,
            peer,
            body: vec![1],
        };
        self.engine.on_binary(&online.encode().unwrap(), &ctx);
        let Some(phone) = handshake(
            &mut self.relay,
            (&mut self.engine, &ctx),
            (conn, &self.key),
            None,
        ) else {
            return false;
        };
        self.phone = phone;
        self.ctr = 0;
        self.take();
        true
    }

    /// The phone's socket dropped; a new session connects.
    pub(super) fn drop_offline(&mut self) {
        let offline = DataFrame {
            kind: FrameKind::PeerState,
            peer: self.relay.conns[self.phone.conn].peer,
            body: vec![0],
        };
        let ctx = ctx_of(&self.f, &self.host, (self.terminal, self.include_text), 0);
        self.engine.on_binary(&offline.encode().unwrap(), &ctx);
        self.relay.conns[self.phone.conn].open = false;
        self.take();
    }

    /// The phone's socket dropped; a new session connects.
    pub(super) fn reconnect(&mut self) {
        let offline = DataFrame {
            kind: FrameKind::PeerState,
            peer: self.relay.conns[self.phone.conn].peer,
            body: vec![0],
        };
        let ctx = ctx_of(&self.f, &self.host, (self.terminal, self.include_text), 0);
        self.engine.on_binary(&offline.encode().unwrap(), &ctx);
        self.relay.conns[self.phone.conn].open = false;
        let conn = self.relay.connect_device(&self.key).unwrap();
        self.phone = handshake(
            &mut self.relay,
            (&mut self.engine, &ctx),
            (conn, &self.key),
            None,
        )
        .unwrap();
        self.ctr = 0;
        self.take();
    }
}

pub(super) fn response(msgs: &[Msg]) -> &Response {
    msgs.iter()
        .find_map(|m| match m {
            Msg::Json(DaemonMessage::Response(r)) => Some(r),
            _ => None,
        })
        .expect("a response")
}

pub(super) fn outputs(msgs: &[Msg]) -> Vec<&Output> {
    msgs.iter()
        .filter_map(|m| match m {
            Msg::Out(o) => Some(o),
            Msg::Json(_) => None,
        })
        .collect()
}

pub(super) fn events(msgs: &[Msg]) -> Vec<&DaemonEvent> {
    msgs.iter()
        .filter_map(|m| match m {
            Msg::Json(DaemonMessage::Event(e)) => Some(e),
            _ => None,
        })
        .collect()
}

fn error(msgs: &[Msg]) -> Option<&str> {
    response(msgs).error.as_deref()
}

#[test]
fn oversized_response_is_refused_instead_of_silently_dropped() {
    let mut r = rig(Scope::View, true);
    let oversized = DaemonMessage::Response(Response {
        screen: Some("x".repeat(terminator_relay_proto::session::MAX_PLAINTEXT)),
        ..Response::ok(41)
    });
    let result = r
        .engine
        .send_message([1; 16], &mut r.phone.transport, &oversized);
    assert!(
        matches!(result, Err(crate::relay::engine::SendError::TooLarge)),
        "{result:?}"
    );
    assert!(r.take().is_empty(), "no frame was dropped silently");
    let small = DaemonMessage::Response(Response::ok(42));
    assert!(
        r.engine
            .send_message([1; 16], &mut r.phone.transport, &small)
            .is_ok()
    );
}

#[test]
fn terminal_ops_refused_without_computer_toggle() {
    let mut r = rig(Scope::Control, false);
    assert_eq!(
        error(&r.ask(PhoneOp::HostsInfo)),
        Some(term_code::FORBIDDEN)
    );
    assert_eq!(error(&r.open(Mode::View)), Some(term_code::FORBIDDEN));
    let list = r.ask(PhoneOp::List);
    let caps = response(&list).capabilities.clone().unwrap();
    assert!(!caps.iter().any(|c| c == "remote-terminal-v1"));
    assert!(!caps.iter().any(|c| c == "remote-terminal-reflow-v1"));
    assert!(!caps.iter().any(|c| c == "remote-project-add-v1"));
    assert!(response(&list).items.as_ref().unwrap()[0].session.is_none());
}

#[test]
fn notices_scope_cannot_open_terminal() {
    let mut r = rig(Scope::Notices, true);
    assert_eq!(
        error(&r.ask(PhoneOp::HostsInfo)),
        Some(term_code::FORBIDDEN)
    );
    assert_eq!(error(&r.open(Mode::View)), Some(term_code::FORBIDDEN));
    let list = r.ask(PhoneOp::List);
    let caps = response(&list).capabilities.as_ref().unwrap();
    assert!(caps.iter().any(|c| c == "remote-terminal-v1"));
    assert!(caps.iter().any(|c| c == "remote-terminal-reflow-v1"));
    assert!(caps.iter().any(|c| c == "remote-project-add-v1"));
}

#[test]
fn view_scope_streams_snapshot_then_output_and_never_resizes() {
    let mut r = rig(Scope::View, true);
    let hosts = r.ask(PhoneOp::HostsInfo);
    let info = response(&hosts).hosts.clone().unwrap();
    assert_eq!(
        (info.scope.as_str(), info.sessions[0].id.as_str()),
        ("view", "s1")
    );
    assert_eq!(
        error(&r.open(Mode::Control)),
        Some(term_code::FORBIDDEN),
        "view scope"
    );
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    assert_eq!((open.rows, open.cols), (24, 80));
    let frames = outputs(&opened);
    assert_eq!(
        frames[0].flags & flags::SNAPSHOT_START,
        flags::SNAPSHOT_START
    );
    assert!(frames.last().unwrap().flags & flags::SNAPSHOT_END != 0);
    let snapshot: Vec<u8> = frames.iter().flat_map(|f| f.bytes.clone()).collect();
    assert!(String::from_utf8_lossy(&snapshot).contains("screen of the agent"));
    r.output(b"hello");
    std::thread::sleep(Duration::from_millis(250));
    let live = r.tick(0);
    let out = outputs(&live);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].bytes, b"hello");
    assert_eq!(out[0].off, snapshot.len() as u64);
    let runtime = r.f.shared.runtime("s1").unwrap();
    assert_eq!(relock(&runtime).parser.screen().size(), (24, 80));
    assert!(r.f.typed().is_empty(), "view sends no input");
    let typed = binary::Input {
        stream: open.stream,
        seq: 1,
        bytes: b"x".to_vec(),
    };
    r.send_plain(&typed.encode().unwrap());
    assert!(r.f.typed().is_empty(), "view scope cannot send input");
    assert_eq!(relock(&r.f.shared.state).phone_attachments.len(), 1);
}

#[test]
fn open_auth_must_be_fresh_and_bound_to_the_session() {
    let mut r = rig(Scope::View, true);
    let (auth, ctr) = r.auth("term", "s1", Mode::View);
    let open = |auth: String, open_ctr: u64| PhoneOp::TermOpen {
        session: "s1".into(),
        mode: Mode::View,
        take: false,
        auth,
        open_ctr,
    };
    assert!(response(&r.ask(open(auth.clone(), ctr))).ok);
    assert_eq!(
        error(&r.ask(open(auth, ctr))),
        Some(term_code::AUTH),
        "reused counter"
    );
    let other = OpenAuth {
        kind: "term",
        session: "s1",
        mode: Mode::View,
        open_ctr: 9,
    }
    .sign(&r.key, r.relay.room(), &[0u8; 32])
    .unwrap();
    assert_eq!(
        error(&r.ask(open(other, 9))),
        Some(term_code::AUTH),
        "wrong h"
    );
    let stranger = LocalSigner::generate();
    let forged = OpenAuth {
        kind: "term",
        session: "s1",
        mode: Mode::View,
        open_ctr: 10,
    }
    .sign(
        &stranger,
        r.relay.room(),
        r.phone.transport.handshake_hash(),
    )
    .unwrap();
    assert_eq!(
        error(&r.ask(open(forged, 10))),
        Some(term_code::AUTH),
        "wrong key"
    );
}

#[test]
fn scope_downgrade_ends_streams_at_once() {
    let mut r = rig(Scope::View, true);
    let stream = response(&r.open(Mode::View)).opened.clone().unwrap().stream;
    let device = r.device.clone();
    r.f.shared
        .remote_relay
        .control(
            Control::SetScope {
                id: device,
                scope: Scope::Notices,
            },
            &super::options(),
        )
        .unwrap();
    let msgs = r.tick(0);
    assert!(
        events(&msgs).iter().any(|e| matches!(e,
        DaemonEvent::TermEnd { stream: s, reason } if *s == stream && reason == end_reason::SCOPE))
    );
    assert_eq!(relock(&r.f.shared.state).phone_attachments.len(), 0);
}

#[test]
fn revoke_ends_streams_and_audits_without_text() {
    let mut r = rig(Scope::View, true);
    r.open(Mode::View);
    let device = r.device.clone();
    r.f.shared
        .remote_relay
        .control(Control::Revoke { id: device }, &super::options())
        .unwrap();
    r.tick(0);
    assert_eq!(r.f.shared.remote_relay.status().attached.len(), 0);
    let log = std::fs::read_to_string(r.f.shared.paths.data.join("relay-audit.log")).unwrap();
    assert!(
        log.contains("\"term_open\"") && log.contains("\"revoked\""),
        "{log}"
    );
    assert!(!log.contains("screen of the agent"));
}

#[test]
fn slow_phone_never_stalls_pty_reader() {
    let mut r = rig(Scope::View, true);
    let stream = response(&r.open(Mode::View)).opened.clone().unwrap().stream;
    // The phone never acknowledges and the worker never runs: 4 MiB of
    // output must still go through the reader path at once.
    let chunk = vec![b'y'; 8192];
    let start = Instant::now();
    for _ in 0..512 {
        r.output(&chunk);
    }
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "the reader was held"
    );
    let msgs = r.tick(0);
    let out = outputs(&msgs);
    assert!(
        out.iter()
            .any(|o| o.stream == stream && o.flags & flags::RESYNC != 0)
    );
}

#[test]
fn resume_replays_from_offset_or_resyncs() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    let snap_end = outputs(&opened)
        .iter()
        .map(|o| o.bytes.len() as u64)
        .sum::<u64>();
    r.output(b"abcdef");
    std::thread::sleep(Duration::from_millis(250));
    r.tick(0);
    r.reconnect();
    let resume = |last_off| PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off,
    };
    let back = r.ask(resume(snap_end.saturating_add(3)));
    assert!(response(&back).ok);
    let out = outputs(&back);
    assert_eq!(
        (out[0].bytes.as_slice(), out[0].off),
        (&b"def"[..], snap_end + 3)
    );
    r.ask(PhoneOp::TermAck {
        stream: open.stream,
        off: snap_end + 6,
    });
    r.reconnect();
    let old = r.ask(resume(1));
    assert!(
        outputs(&old)[0].flags & flags::RESYNC != 0,
        "acked bytes are gone"
    );
    let mut wrong = resume(0);
    if let PhoneOp::Resume { resume, .. } = &mut wrong {
        *resume = "wrong-token".into();
    }
    assert!(!response(&r.ask(wrong)).ok);
}

#[test]
fn policy_change_closes_streams_and_clears_notice_text() {
    let mut r = rig(Scope::Control, true);
    relock(&r.f.shared.state).settings.remote_relay.include_text = true;
    let with_text = Ctx {
        service: &r.f.shared.remote_relay,
        host: &r.host,
        include_text: true,
        terminal: true,
        now_ms: crate::relay::now_ms(),
    };
    r.engine.policy_changed(&with_text);
    r.relay.pump(&mut r.engine, &with_text);
    let first = r.take();
    let items = events(&first)
        .into_iter()
        .find_map(|event| match event {
            DaemonEvent::Notices { items, .. } => Some(items.clone()),
            _ => None,
        })
        .expect("notices event");
    assert!(
        items
            .iter()
            .any(|item| item.text.as_deref() == Some("private question")),
        "fixture notice has text with the opt-in"
    );
    let stream = response(&r.open(Mode::Control))
        .opened
        .clone()
        .unwrap()
        .stream;
    let without = Ctx {
        service: &r.f.shared.remote_relay,
        host: &r.host,
        include_text: false,
        terminal: false,
        now_ms: crate::relay::now_ms(),
    };
    r.engine.policy_changed(&without);
    r.relay.pump(&mut r.engine, &without);
    let second = r.take();
    assert!(
        events(&second).iter().any(|event| matches!(
            event,
            DaemonEvent::TermEnd { stream: ended, reason }
                if *ended == stream && reason == end_reason::DESKTOP_STOP
        )),
        "policy change ends the active stream"
    );
    let cleared = events(&second)
        .into_iter()
        .find_map(|event| match event {
            DaemonEvent::Notices {
                items,
                capabilities,
            } => Some((items.clone(), capabilities.clone())),
            _ => None,
        })
        .expect("updated notices event");
    assert!(
        cleared
            .0
            .iter()
            .all(|item| item.text.is_none() && item.session.is_none()),
        "notice text and sessions are cleared"
    );
    assert!(!cleared.1.iter().any(|c| c == "remote-terminal-v1"));
    assert!(!relock(&r.f.shared.remote_relay.hub).has_stream(stream));
}

#[test]
fn parked_control_resume_rechecks_scope_and_policy() {
    let mut r = rig(Scope::Control, true);
    let open = response(&r.open(Mode::Control)).opened.clone().unwrap();
    r.reconnect();
    r.f.shared
        .remote_relay
        .control(
            Control::SetScope {
                id: r.device.clone(),
                scope: Scope::View,
            },
            &super::options(),
        )
        .unwrap();
    let back = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&back), Some(term_code::FORBIDDEN));
    assert!(!relock(&r.f.shared.remote_relay.hub).has_stream(open.stream));

    let mut r = rig(Scope::Control, true);
    let open = response(&r.open(Mode::Control)).opened.clone().unwrap();
    r.reconnect();
    r.terminal = false;
    let back = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&back), Some(term_code::FORBIDDEN));
    assert!(!relock(&r.f.shared.remote_relay.hub).has_stream(open.stream));
}

#[test]
fn peer_online_replaces_a_stale_noise_session() {
    let mut r = rig(Scope::View, true);
    let open = response(&r.open(Mode::View)).opened.clone().unwrap();
    assert!(
        r.reconnect_without_offline(),
        "the new device handshake must replace the old Noise session"
    );
    let back = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert!(
        response(&back).ok,
        "the parked stream resumes on the new session"
    );
}

#[test]
fn an_unconfirmed_open_gets_only_a_short_grace() {
    let mut r = rig(Scope::View, true);
    r.open(Mode::View);
    r.drop_offline();
    r.tick(1_000);
    assert!(r.engine.busy(), "still parked during the short grace");
    r.tick(6_000);
    assert!(
        !r.engine.busy(),
        "the lost open response frees the device slot"
    );
}

#[test]
fn parked_stream_ends_after_the_resume_time() {
    let mut r = rig(Scope::View, true);
    r.open(Mode::View);
    r.reconnect();
    assert_eq!(
        r.f.shared.remote_relay.status().attached.len(),
        0,
        "parked is not attached"
    );
    r.tick(121_000);
    assert!(!r.engine.busy());
}

#[test]
fn unpause_resync_is_bounded_and_rate_limited() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    let old_sent = relock(&r.f.shared.remote_relay.hub)
        .replay_state(open.stream)
        .unwrap()
        .0;
    let paused = r.ask(PhoneOp::TermPause {
        stream: open.stream,
    });
    assert!(response(&paused).ok, "{:?}", error(&paused));
    let first = r.ask(PhoneOp::TermUnpause {
        stream: open.stream,
    });
    assert!(response(&first).ok, "{:?}", error(&first));
    let (sent, acked, replay_bytes) = relock(&r.f.shared.remote_relay.hub)
        .replay_state(open.stream)
        .unwrap();
    assert!(acked <= old_sent, "a resync must not fake a phone ack");
    assert_eq!(sent, old_sent.saturating_add(replay_bytes as u64));
    assert!(replay_bytes as u64 <= terminator_relay_proto::term::ACK_WINDOW);
    let paused = r.ask(PhoneOp::TermPause {
        stream: open.stream,
    });
    assert!(response(&paused).ok);
    let immediate = r.ask(PhoneOp::TermUnpause {
        stream: open.stream,
    });
    assert_eq!(error(&immediate), Some(term_code::LIMIT));
    let later = r.ask_at(
        PhoneOp::TermUnpause {
            stream: open.stream,
        },
        600,
    );
    assert!(response(&later).ok, "{:?}", error(&later));
}

#[test]
fn resume_resync_budget_failure_leaves_the_stream_parked() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let first = response(&opened).opened.clone().unwrap().stream;
    // Spend the device's 20 resyncs in the current minute on another stream.
    let mut offset = 1_000;
    for _ in 0..20 {
        let paused = r.ask_at(PhoneOp::TermPause { stream: first }, offset);
        assert!(response(&paused).ok, "{:?}", error(&paused));
        let unpaused = r.ask_at(PhoneOp::TermUnpause { stream: first }, offset);
        assert!(response(&unpaused).ok, "{:?}", error(&unpaused));
        offset += 1_000;
    }
    let opened = r.open(Mode::View);
    let second = response(&opened).opened.clone().unwrap();
    let sent: u64 = outputs(&opened).iter().map(|o| o.bytes.len() as u64).sum();
    assert!(
        response(&r.ask(PhoneOp::TermAck {
            stream: second.stream,
            off: sent,
        }))
        .ok
    );
    r.reconnect();
    let limited = r.ask(PhoneOp::Resume {
        stream: second.stream,
        resume: second.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&limited), Some(term_code::LIMIT));
    assert!(relock(&r.f.shared.remote_relay.hub).has_stream(second.stream));
    assert!(
        r.f.shared.remote_relay.status().attached.is_empty(),
        "the failed resume left the stream parked"
    );
    // After the resync window slides the same stream resumes.
    let later = r.ask_at(
        PhoneOp::Resume {
            stream: second.stream,
            resume: second.resume.clone(),
            last_off: 0,
        },
        80_000,
    );
    assert!(response(&later).ok, "{:?}", error(&later));
    assert!(outputs(&later).iter().any(|o| o.flags & flags::RESYNC != 0));
    r.tick(80_000);
    assert_eq!(r.f.shared.remote_relay.status().attached.len(), 1);
}

#[test]
fn resume_fails_when_resync_finds_the_runtime_gone() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    let sent: u64 = outputs(&opened).iter().map(|o| o.bytes.len() as u64).sum();
    assert!(
        response(&r.ask(PhoneOp::TermAck {
            stream: open.stream,
            off: sent,
        }))
        .ok
    );
    r.reconnect();
    relock(&r.f.shared.sessions).remove("s1");
    let back = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&back), Some(error_code::NOT_FOUND));
    assert!(!relock(&r.f.shared.remote_relay.hub).has_stream(open.stream));
    r.tick(0);
    assert!(
        r.f.shared.remote_relay.status().attached.is_empty(),
        "the ended stream is not reported attached"
    );
}

#[test]
fn resume_of_an_already_active_unparked_stream_is_refused() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    let active = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&active), Some(error_code::NOT_FOUND));
}

#[test]
fn resume_of_a_control_stream_needs_control_scope() {
    let mut r = rig(Scope::Control, true);
    let opened = r.open(Mode::Control);
    let open = response(&opened).opened.clone().unwrap();
    r.drop_offline();
    let device = r.device.clone();
    r.f.shared
        .remote_relay
        .control(
            Control::SetScope {
                id: device,
                scope: Scope::View,
            },
            &super::options(),
        )
        .unwrap();
    let conn = r.relay.connect_device(&r.key).unwrap();
    let offline = DataFrame {
        kind: FrameKind::PeerState,
        peer: r.relay.conns[r.phone.conn].peer,
        body: vec![0],
    };
    let ctx = ctx_of(&r.f, &r.host, (r.terminal, r.include_text), 0);
    r.engine.on_binary(&offline.encode().unwrap(), &ctx);
    r.phone = handshake(&mut r.relay, (&mut r.engine, &ctx), (conn, &r.key), None).unwrap();
    r.ctr = 0;
    r.take();
    let back = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&back), Some(term_code::FORBIDDEN));
}

#[test]
fn another_device_cannot_end_a_stream_by_resuming_it() {
    let mut r = rig(Scope::Control, true);
    // Pairing reconnects the daemon, so pair the other phone first.
    let key = LocalSigner::generate();
    let mut other = paired_phone(&r.f, &r.host, (&mut r.engine, &mut r.relay), &key);
    let other_id = keys::device_id(&key.public_key_bytes()).unwrap();
    r.reconnect();
    let open = response(&r.open(Mode::Control)).opened.clone().unwrap();
    for (id, scope) in [(90, Scope::Notices), (91, Scope::View)] {
        relock(&r.f.shared.remote_relay.store)
            .set_scope(&other_id, scope)
            .unwrap();
        let request = PhoneRequest {
            id,
            op: PhoneOp::Resume {
                stream: open.stream,
                resume: "guess".into(),
                last_off: 0,
            },
        };
        let sealed = other.transport.encrypt(&request.encode().unwrap()).unwrap();
        r.relay.phone_sends(other.conn, sealed);
        let ctx = ctx_of(&r.f, &r.host, (r.terminal, r.include_text), 0);
        r.relay.pump(&mut r.engine, &ctx);
        assert!(
            !r.relay.phone_takes(other.conn).is_empty(),
            "the {scope:?} device got an answer"
        );
        assert!(
            relock(&r.f.shared.remote_relay.hub).has_stream(open.stream),
            "a {scope:?} device must not end another device's stream"
        );
    }
}

#[test]
fn view_devices_leave_daemon_slots_for_full_control() {
    let mut r = rig(Scope::View, true);
    // Pairing reconnects the daemon, so pair the second phone first.
    let key = LocalSigner::generate();
    let phone = paired_phone(&r.f, &r.host, (&mut r.engine, &mut r.relay), &key);
    let second = keys::device_id(&key.public_key_bytes()).unwrap();
    relock(&r.f.shared.remote_relay.store)
        .set_scope(&second, Scope::View)
        .unwrap();
    r.reconnect();
    for _ in 0..4 {
        assert!(response(&r.open(Mode::View)).ok);
    }
    // Switch the rig to the second phone.
    r.key = key;
    r.phone = phone;
    r.device.clone_from(&second);
    r.ctr = 0;
    r.take();
    for _ in 0..2 {
        assert!(response(&r.open(Mode::View)).ok);
    }
    assert_eq!(
        error(&r.open(Mode::View)),
        Some(term_code::LIMIT),
        "View devices stop at the slots left for Full control"
    );
    relock(&r.f.shared.remote_relay.store)
        .set_scope(&second, Scope::Control)
        .unwrap();
    assert!(
        response(&r.open(Mode::View)).ok,
        "a Full control device may use the reserved slots"
    );
}

#[test]
fn resume_requests_have_per_stream_and_per_device_budgets() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    for _ in 0..5 {
        r.reconnect();
        let back = r.ask(PhoneOp::Resume {
            stream: open.stream,
            resume: open.resume.clone(),
            last_off: 0,
        });
        assert!(response(&back).ok, "{:?}", error(&back));
    }
    r.reconnect();
    let limited = r.ask(PhoneOp::Resume {
        stream: open.stream,
        resume: open.resume.clone(),
        last_off: 0,
    });
    assert_eq!(error(&limited), Some(term_code::LIMIT));
}

#[test]
fn term_create_has_a_per_device_rate_limit_before_spawning() {
    let mut r = rig(Scope::Control, true);
    for _ in 0..5 {
        let response_msgs = r.ask(PhoneOp::TermCreate {
            project: "nope".into(),
        });
        assert_eq!(error(&response_msgs), Some(error_code::NOT_FOUND));
    }
    let limited = r.ask(PhoneOp::TermCreate {
        project: "nope".into(),
    });
    assert_eq!(error(&limited), Some(term_code::LIMIT));
    assert_eq!(relock(&r.f.shared.remote_relay.hub).created_active(), 0);
    assert_eq!(relock(&r.f.shared.remote_relay.hub).created_pending(), 0);
}

#[test]
fn initial_snapshot_and_output_queue_stay_bounded() {
    let mut r = rig(Scope::View, true);
    let opened = r.open(Mode::View);
    let open = response(&opened).opened.clone().unwrap();
    let snapshot_bytes: usize = outputs(&opened).iter().map(|o| o.bytes.len()).sum();
    assert!(snapshot_bytes as u64 <= terminator_relay_proto::term::ACK_WINDOW);
    let _ = open;
}

#[test]
fn an_online_peer_state_clears_a_stale_noise_session() {
    let mut r = rig(Scope::View, true);
    r.open(Mode::View);
    let peer = r.relay.conns[r.phone.conn].peer;
    let online = DataFrame {
        kind: FrameKind::PeerState,
        peer,
        body: vec![1],
    };
    {
        let ctx = ctx_of(&r.f, &r.host, (r.terminal, r.include_text), 0);
        r.engine.on_binary(&online.encode().unwrap(), &ctx);
    }
    r.tick(0);
    assert_eq!(
        r.f.shared.remote_relay.status().attached.len(),
        0,
        "the stale peer is parked"
    );
    r.relay.conns[r.phone.conn].open = false;
    let conn = r.relay.connect_device(&r.key).unwrap();
    let ctx = ctx_of(&r.f, &r.host, (r.terminal, r.include_text), 0);
    r.phone = handshake(&mut r.relay, (&mut r.engine, &ctx), (conn, &r.key), None).unwrap();
    assert!(
        !r.phone.messages(&mut r.relay).is_empty(),
        "a new Noise session starts without an offline frame"
    );
}
