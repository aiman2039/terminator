//! The relay client without IO: relay frames in, relay frames out.
//!
//! One Noise handshake per peer. A peer whose id is a paired device must
//! prove its listed key; any other peer is a pairing session and must prove
//! the QR secret while a pairing slot is open. A pairing session gets no
//! operations: only an explicit Approve adds its device.
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use terminator_core::remote_relay::Connection;
use terminator_relay_proto::app::{
    DaemonEvent, DaemonMessage, NoticeItem, PhoneOp, PhoneRequest, Response, error_code,
};
use terminator_relay_proto::control::{ControlFrame, devices_frame, signed_hello};
use terminator_relay_proto::frame::{DataFrame, FrameKind};
use terminator_relay_proto::keys::b64;
use terminator_relay_proto::pairing::PairingSecret;
use terminator_relay_proto::session::{DaemonHandshake, Expect, MAX_PLAINTEXT, Transport};

mod notices;
mod pairing;
mod remote;

use super::ops::{self, Host};
use super::store::Identity;
use super::{Command, Service};
use crate::server::relock;

/// Notices are read at most this often.
const NOTICES_EVERY_MS: u64 = 1_000;

/// One frame for the relay socket.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Out {
    Text(String),
    Binary(Vec<u8>),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SendError {
    Encode,
    TooLarge,
    Encrypt,
    Frame,
}

/// What one engine call may use.
pub(super) struct Ctx<'a> {
    pub service: &'a Service,
    pub host: &'a dyn Host,
    pub include_text: bool,
    /// Terminal access on this computer (`remote-terminal-v1`).
    pub terminal: bool,
    pub now_ms: u64,
}

/// One data frame from a peer.
#[derive(Clone, Copy)]
struct Msg<'a> {
    peer: [u8; 16],
    body: &'a [u8],
}

enum Peer {
    Handshake(DaemonHandshake, Role),
    /// A paired device with its id.
    Session(Transport, String),
    /// A pairing phone that waits for Approve.
    Pending(Transport),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Device,
    Pairing,
}

struct PairingRun {
    secret: PairingSecret,
    expires_ms: u64,
    peer: Option<[u8; 16]>,
    /// Key, name and code of the phone that proved the secret.
    phone: Option<(Vec<u8>, String, String)>,
}

pub(super) struct Engine {
    identity: Arc<Identity>,
    peers: HashMap<[u8; 16], Peer>,
    pairing: Option<PairingRun>,
    /// The relay accepted our hello on this socket.
    ready: bool,
    sent_version: Option<u64>,
    notices: Option<Vec<NoticeItem>>,
    notices_at: u64,
    pushed_notices: VecDeque<String>,
    outbox: Vec<Out>,
    busy: bool,
}

impl Engine {
    pub(super) fn new(identity: Arc<Identity>) -> Self {
        Self {
            identity,
            peers: HashMap::new(),
            pairing: None,
            ready: false,
            sent_version: None,
            notices: None,
            notices_at: 0,
            pushed_notices: VecDeque::new(),
            outbox: Vec::new(),
            busy: false,
        }
    }

    pub(super) fn take_outbox(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.outbox)
    }

    pub(super) fn ready(&self) -> bool {
        self.ready
    }

    pub(super) fn room_id(&self) -> &str {
        &self.identity.room_id
    }

    fn room(&self) -> &str {
        &self.identity.room_id
    }

    fn send_control(&mut self, frame: terminator_relay_proto::Result<ControlFrame>) {
        if let Ok(text) = frame.and_then(|f| f.to_json()) {
            self.outbox.push(Out::Text(text));
        }
    }

    fn send_data(&mut self, peer: [u8; 16], body: Vec<u8>) {
        if let Ok(bytes) = DataFrame::data(peer, body).encode() {
            self.outbox.push(Out::Binary(bytes));
        }
    }

    /// Encrypts and queues one message. A message that cannot be encoded,
    /// is too large for one frame, or cannot be encrypted is logged and
    /// returned as an error instead of being dropped without a trace.
    pub(super) fn send_message(
        &mut self,
        peer: [u8; 16],
        transport: &mut Transport,
        message: &DaemonMessage,
    ) -> Result<(), SendError> {
        let plain = message.encode().map_err(|_| {
            crate::console::Console::err(format_args!("relay: message encode failed"));
            SendError::Encode
        })?;
        if plain.len() > MAX_PLAINTEXT {
            crate::console::Console::err(format_args!(
                "relay: dropped oversized message ({} bytes, limit {MAX_PLAINTEXT})",
                plain.len()
            ));
            return Err(SendError::TooLarge);
        }
        let sealed = transport.encrypt(&plain).map_err(|_| {
            crate::console::Console::err(format_args!("relay: message encryption failed"));
            SendError::Encrypt
        })?;
        let bytes = DataFrame::data(peer, sealed).encode().map_err(|_| {
            crate::console::Console::err(format_args!("relay: data frame encode failed"));
            SendError::Frame
        })?;
        self.outbox.push(Out::Binary(bytes));
        Ok(())
    }

    /// The socket closed: sessions end, a phone waiting for Approve too.
    pub(super) fn disconnected(&mut self, service: &Service, shared: &Arc<crate::server::Shared>) {
        self.peers.clear();
        super::gateway::all_gone(shared, super::now_ms());
        service.clear_push_notices();
        self.busy = false;
        self.ready = false;
        self.sent_version = None;
        self.outbox.clear();
        if let Some(run) = &mut self.pairing {
            run.peer = None;
            if run.phone.take().is_some() {
                self.fail_pairing(service, "The relay connection ended");
            }
        }
    }

    /// A text frame from the relay.
    pub(super) fn on_text(&mut self, text: &str, ctx: &Ctx<'_>) {
        let Ok(frame) = ControlFrame::from_json(text) else {
            return; // "pong" and unknown frames.
        };
        match frame {
            ControlFrame::Challenge { nonce } => {
                let hello = signed_hello(&self.identity.signer, self.room(), &nonce, true);
                self.send_control(hello);
            }
            ControlFrame::Ok { .. } => {
                self.ready = true;
                ctx.service.set_connection(Connection::Connected, None);
                self.sync_devices(ctx);
                self.send_slot(ctx.now_ms);
            }
            ControlFrame::Error { code } => {
                let error = format!("The relay refused: {code:?}");
                // After `ok`, an error such as `push_failed` answers one frame
                // and the socket stays open: still connected. A refusal that
                // closes the socket ends it in the worker.
                let connection = if self.ready {
                    Connection::Connected
                } else {
                    Connection::Connecting
                };
                ctx.service.set_connection(connection, Some(error));
            }
            _ => {}
        }
    }

    /// A binary frame from the relay.
    pub(super) fn on_binary(&mut self, bytes: &[u8], ctx: &Ctx<'_>) {
        let Ok(frame) = DataFrame::decode(bytes) else {
            return;
        };
        match frame.kind {
            FrameKind::PeerState => match frame.peer_online() {
                Some(false) => self.peer_gone(frame.peer, ctx),
                Some(true) => self.peer_online(frame.peer, ctx),
                None => {}
            },
            FrameKind::Data => self.on_data(frame.peer, &frame.body, ctx),
        }
    }

    fn peer_gone(&mut self, peer: [u8; 16], ctx: &Ctx<'_>) {
        self.peers.remove(&peer);
        super::gateway::peer_gone(ctx.host.shared(), peer, super::now_ms());
        let pairing_peer = self.pairing.as_ref().and_then(|run| run.peer);
        if pairing_peer == Some(peer) {
            self.fail_pairing(ctx.service, "The iPhone went offline");
            self.close_slot();
        }
    }

    /// The relay says this peer connected again: an older Noise session of
    /// the same id is stale and the streams of it wait for `resume`.
    fn peer_online(&mut self, peer: [u8; 16], ctx: &Ctx<'_>) {
        if self.peers.remove(&peer).is_some() {
            super::gateway::peer_gone(ctx.host.shared(), peer, super::now_ms());
        }
    }

    fn on_data(&mut self, peer: [u8; 16], body: &[u8], ctx: &Ctx<'_>) {
        let msg = Msg { peer, body };
        match self.peers.remove(&peer) {
            None => self.start_handshake(msg, ctx),
            Some(Peer::Handshake(handshake, Role::Device)) => self.device_bind(msg, handshake, ctx),
            Some(Peer::Handshake(handshake, Role::Pairing)) => {
                self.pairing_bind(msg, handshake, ctx);
            }
            Some(Peer::Session(transport, device)) => {
                let mut session = (transport, device);
                self.on_request(msg, &mut session, ctx);
                let (transport, device) = session;
                self.peers.insert(peer, Peer::Session(transport, device));
            }
            // No operations before Approve.
            Some(pending @ Peer::Pending(_)) => {
                self.peers.insert(peer, pending);
            }
        }
    }

    fn start_handshake(&mut self, msg: Msg<'_>, ctx: &Ctx<'_>) {
        let known = relock(&ctx.service.store).find(&b64(&msg.peer)).is_some();
        let role = if known {
            Role::Device
        } else if let Some(run) = self.pairing.as_mut().filter(|run| run.peer.is_none()) {
            run.peer = Some(msg.peer);
            Role::Pairing
        } else {
            return;
        };
        let Ok((handshake, msg2)) =
            DaemonHandshake::respond(self.room(), msg.body, &self.identity.signer)
        else {
            return;
        };
        self.send_data(msg.peer, msg2);
        self.peers
            .insert(msg.peer, Peer::Handshake(handshake, role));
    }

    /// A paired device: its key must be in the stored list and its id must
    /// be the peer id the relay set.
    fn device_bind(&mut self, msg: Msg<'_>, handshake: DaemonHandshake, ctx: &Ctx<'_>) {
        let list = relock(&ctx.service.store).list();
        let Ok((mut transport, bind)) = handshake.read_device_bind(msg.body, Expect::Paired(&list))
        else {
            return;
        };
        if bind.device_id != b64(&msg.peer) {
            return;
        }
        let items = ops::with_sessions(ctx.host.notices(ctx.include_text), ctx.terminal);
        let event = DaemonMessage::Event(DaemonEvent::Notices {
            items,
            capabilities: ops::capabilities(ctx.terminal),
        });
        let _ = self.send_message(msg.peer, &mut transport, &event);
        self.peers
            .insert(msg.peer, Peer::Session(transport, bind.device_id));
        self.publish_online(ctx.service);
    }

    fn on_request(&mut self, msg: Msg<'_>, session: &mut (Transport, String), ctx: &Ctx<'_>) {
        let (transport, device) = session;
        let Ok(plain) = transport.decrypt(msg.body) else {
            return;
        };
        let Some(plain) = self.terminal_message(msg.peer, (transport, device), (plain, ctx)) else {
            return;
        };
        let response = match PhoneRequest::decode(&plain) {
            Err(_) => Response::error(request_id(&plain), error_code::INVALID),
            Ok(PhoneRequest {
                id,
                op: PhoneOp::Apns { token },
            }) => match relock(&ctx.service.store).set_apns(device, &token) {
                Ok(()) => Response::ok(id),
                Err(_) => Response::error(id, error_code::NOT_FOUND),
            },
            Ok(PhoneRequest { id, op }) => {
                let name = relock(&ctx.service.store)
                    .find(device)
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                ops::answer_from(
                    ctx.host,
                    (id, op),
                    (ctx.include_text, ctx.terminal),
                    (device, &name, msg.peer),
                )
            }
        };
        if response.deferred != Some(true) {
            let _ = self.send_message(msg.peer, transport, &DaemonMessage::Response(response));
        }
    }

    /// Sends a changed device list and ends sessions of removed devices.
    fn sync_devices(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        if self.sent_version.is_none()
            && let Err(error) = relock(&ctx.service.store).bump_version()
        {
            ctx.service.set_connection(
                Connection::Connected,
                Some(format!("Cannot save device list version: {error:#}")),
            );
            return;
        }
        let list = relock(&ctx.service.store).list();
        if self.sent_version == Some(list.version) {
            return;
        }
        let frame = devices_frame(&self.identity.signer, self.room(), &list);
        self.send_control(frame);
        self.sent_version = Some(list.version);
        self.peers.retain(|_, peer| match peer {
            Peer::Session(_, id) => list.devices.iter().any(|d| d.id == *id),
            _ => true,
        });
        self.publish_online(ctx.service);
    }

    fn publish_online(&self, service: &Service) {
        let online = self
            .peers
            .values()
            .filter_map(|peer| match peer {
                Peer::Session(_, id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        relock(&service.view).online = online;
    }

    /// Commands, pairing expiry, device list changes and notice changes.
    pub(super) fn tick(&mut self, ctx: &Ctx<'_>) {
        for command in ctx.service.take_commands() {
            self.command(command, ctx);
        }
        if self
            .pairing
            .as_ref()
            .is_some_and(|run| ctx.now_ms >= run.expires_ms)
        {
            self.fail_pairing(ctx.service, "Pairing timed out");
            self.close_slot();
        }
        self.sync_devices(ctx);
        if self.ready && ctx.now_ms >= self.notices_at.saturating_add(NOTICES_EVERY_MS) {
            self.notices_at = ctx.now_ms;
            self.check_notices(ctx);
        }
        let review_switches = {
            let options = relock(&ctx.host.shared().state)
                .settings
                .remote_relay
                .clone();
            options.enabled && options.terminal && !ctx.service.policy_blocks_terminal()
        };
        if !review_switches && ctx.service.review.busy() && ctx.service.review.cancel_all() {
            super::gateway::cancel_all_reviews(ctx.host.shared());
        }
        self.tick_terminal(ctx);
        self.tick_review(ctx);
    }

    /// A managed policy change ends active streams and replaces cached
    /// notices immediately, so old notice text is cleared at once.
    pub(super) fn policy_changed(&mut self, ctx: &Ctx<'_>) {
        self.stop_streams(None, ctx);
        self.notices = None;
        self.notices_at = ctx.now_ms;
        self.check_notices(ctx);
    }

    /// Streams are open: the worker polls fast.
    pub(super) fn busy(&self) -> bool {
        self.busy
    }
}

/// The `id` of a request that failed validation, so the phone can match
/// the error.
fn request_id(plain: &[u8]) -> u64 {
    serde_json::from_slice::<serde_json::Value>(plain)
        .ok()
        .and_then(|v| v.get("id").and_then(serde_json::Value::as_u64))
        .unwrap_or(0)
}
