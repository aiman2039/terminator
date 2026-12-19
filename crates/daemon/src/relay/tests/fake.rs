//! A small in-memory relay: the room rules of `docs/PHONE_RELAY.md` that the
//! daemon depends on (signed hello, signed device list and pairing slot,
//! data routing by peer id, kicks), and a phone made with `relay-proto`.
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{DaemonMessage, PhoneOp, PhoneRequest};
use terminator_relay_proto::control::{
    self, ControlFrame, DeviceList, PairingSlot, PushRequest, RoomKey, Verified,
};
use terminator_relay_proto::frame::{DataFrame, FrameKind};
use terminator_relay_proto::keys::{self, b64};
use terminator_relay_proto::session::{PairingProof, PhoneHandshake, Transport};

use crate::relay::engine::{Ctx, Engine, Out};

/// A phone socket.
pub(super) struct Conn {
    pub peer: [u8; 16],
    pub inbox: Vec<Vec<u8>>,
    pub open: bool,
    device: Option<String>,
}

pub(super) struct FakeRelay {
    room: String,
    daemon_pub: Vec<u8>,
    nonce: [u8; 32],
    pub devices: DeviceList,
    pub slot: PairingSlot,
    pub last_pairing: Option<PairingSlot>,
    pub pushes: Vec<PushRequest>,
    pub conns: Vec<Conn>,
    /// Simulate a new relay; false is an older relay without pairing versions.
    pub versioned_pairing: bool,
    to_daemon: Vec<Out>,
}

impl FakeRelay {
    pub(super) fn new(daemon_pub: &[u8]) -> Self {
        Self {
            room: keys::room_id(daemon_pub).unwrap(),
            daemon_pub: daemon_pub.to_vec(),
            nonce: keys::random_bytes(),
            devices: DeviceList::default(),
            slot: PairingSlot::closed(),
            last_pairing: None,
            pushes: Vec::new(),
            conns: Vec::new(),
            versioned_pairing: true,
            to_daemon: Vec::new(),
        }
    }

    pub(super) fn room(&self) -> &str {
        &self.room
    }

    /// The daemon socket opened: the relay sends its challenge.
    pub(super) fn daemon_connects(&mut self) {
        let challenge = ControlFrame::Challenge {
            nonce: b64(&self.nonce),
        };
        self.to_daemon.push(Out::Text(challenge.to_json().unwrap()));
    }

    fn deliver(&mut self, out: Out) {
        match out {
            Out::Text(text) => self.daemon_text(&text),
            Out::Binary(bytes) => {
                let frame = DataFrame::decode(&bytes).unwrap();
                if let Some(conn) = self
                    .conns
                    .iter_mut()
                    .find(|c| c.open && c.peer == frame.peer)
                {
                    conn.inbox.push(frame.body);
                } else {
                    let offline = DataFrame {
                        kind: FrameKind::PeerState,
                        peer: frame.peer,
                        body: vec![0],
                    };
                    self.to_daemon.push(Out::Binary(offline.encode().unwrap()));
                }
            }
        }
    }

    fn daemon_text(&mut self, text: &str) {
        let frame = ControlFrame::from_json(text).unwrap();
        if let ControlFrame::Hello(hello) = &frame {
            let key = control::verify_hello(hello, &self.room, &self.nonce).unwrap();
            assert_eq!(key, self.daemon_pub);
            let ok = ControlFrame::Ok {
                peer_online: false,
                pairing_version: self.versioned_pairing,
            };
            self.to_daemon.push(Out::Text(ok.to_json().unwrap()));
            return;
        }
        let room = RoomKey {
            room_id: &self.room,
            daemon_pub: &self.daemon_pub,
        };
        match control::verify_frame(&frame, room, crate::relay::now_ms()).unwrap() {
            Verified::Devices(list) => {
                if list.version > self.devices.version || self.devices.devices.is_empty() {
                    for conn in &mut self.conns {
                        let kept = conn
                            .device
                            .as_ref()
                            .is_none_or(|id| list.devices.iter().any(|d| d.id == *id));
                        conn.open &= kept;
                    }
                    self.devices = list;
                }
            }
            Verified::Pairing(slot) => {
                self.last_pairing = Some(slot.clone());
                self.slot = slot.clone();
                if !slot.is_open() {
                    // A closed slot closes pairing sockets at once, so the
                    // order of `paired` and the close frame matters.
                    for conn in &mut self.conns {
                        if conn.device.is_none() {
                            conn.open = false;
                        }
                    }
                }
            }
            Verified::Push(push) => self.pushes.push(push),
        }
    }

    /// A device hello: its key must be in the signed list.
    pub(super) fn connect_device(&mut self, signer: &LocalSigner) -> Option<usize> {
        let hello = control::signed_hello(signer, &self.room, &b64(&self.nonce), false).unwrap();
        let ControlFrame::Hello(hello) = hello else {
            return None;
        };
        let key = control::verify_hello(&hello, &self.room, &self.nonce).ok()?;
        let entry = self.devices.find_key(&key)?;
        let id = entry.id.clone();
        let peer = keys::unb64_array::<16>(&id).unwrap();
        Some(self.add_conn(peer, Some(id)))
    }

    /// A pairing hello: the token must open the slot; single use.
    pub(super) fn connect_pairing(&mut self, token: &[u8; 32]) -> Option<usize> {
        if !self.slot.accepts(token, crate::relay::now_ms()) {
            return None;
        }
        self.slot = PairingSlot::closed();
        Some(self.add_conn(keys::random_bytes(), None))
    }

    fn add_conn(&mut self, peer: [u8; 16], device: Option<String>) -> usize {
        self.conns.push(Conn {
            peer,
            inbox: Vec::new(),
            open: true,
            device,
        });
        self.conns.len().saturating_sub(1)
    }

    pub(super) fn phone_sends(&mut self, conn: usize, body: Vec<u8>) {
        assert!(self.conns[conn].open, "closed sockets send nothing");
        let frame = DataFrame::data(self.conns[conn].peer, body);
        self.to_daemon.push(Out::Binary(frame.encode().unwrap()));
    }

    pub(super) fn phone_takes(&mut self, conn: usize) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.conns[conn].inbox)
    }

    /// Runs the engine until no frame moves.
    pub(super) fn pump(&mut self, engine: &mut Engine, ctx: &Ctx<'_>) {
        for _ in 0..32 {
            let inbound = std::mem::take(&mut self.to_daemon);
            for frame in &inbound {
                match frame {
                    Out::Text(text) => engine.on_text(text, ctx),
                    Out::Binary(bytes) => engine.on_binary(bytes, ctx),
                }
            }
            let outbound = engine.take_outbox();
            if inbound.is_empty() && outbound.is_empty() {
                return;
            }
            for out in outbound {
                self.deliver(out);
            }
        }
        panic!("the engine and the relay did not settle");
    }
}

/// A phone session over the fake relay.
pub(super) struct Phone {
    pub conn: usize,
    pub transport: Transport,
    pub sas: String,
    next_id: u64,
}

/// Runs the Noise handshake from the phone side; the daemon answers
/// through `pump`.
pub(super) fn handshake(
    relay: &mut FakeRelay,
    (engine, ctx): (&mut Engine, &Ctx<'_>),
    (conn, signer): (usize, &LocalSigner),
    proof: Option<PairingProof<'_>>,
) -> Option<Phone> {
    let fingerprint = keys::fingerprint(&relay.daemon_pub);
    let (mut start, msg1) = PhoneHandshake::start(relay.room()).unwrap();
    relay.phone_sends(conn, msg1);
    relay.pump(engine, ctx);
    let msg2 = relay.phone_takes(conn).pop()?;
    start.read_message2(&msg2, &fingerprint).unwrap();
    let sas = start.sas().unwrap();
    let (transport, msg3) = start.finish(signer, proof).unwrap();
    relay.phone_sends(conn, msg3);
    relay.pump(engine, ctx);
    Some(Phone {
        conn,
        transport,
        sas,
        next_id: 0,
    })
}

impl Phone {
    /// Decrypts everything the daemon sent this phone.
    pub(super) fn messages(&mut self, relay: &mut FakeRelay) -> Vec<DaemonMessage> {
        relay
            .phone_takes(self.conn)
            .into_iter()
            .map(|body| DaemonMessage::decode(&self.transport.decrypt(&body).unwrap()).unwrap())
            .collect()
    }

    /// Sends one request and returns the messages that came back.
    pub(super) fn ask(
        &mut self,
        relay: &mut FakeRelay,
        (engine, ctx): (&mut Engine, &Ctx<'_>),
        op: PhoneOp,
    ) -> Vec<DaemonMessage> {
        self.next_id = self.next_id.saturating_add(1);
        let request = PhoneRequest {
            id: self.next_id,
            op,
        };
        let sealed = self.transport.encrypt(&request.encode().unwrap()).unwrap();
        relay.phone_sends(self.conn, sealed);
        relay.pump(engine, ctx);
        self.messages(relay)
    }
}
