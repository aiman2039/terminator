//! The relay client without IO: relay frames in, relay frames out.
//!
//! One Noise handshake per peer. A peer whose id is a paired device must
//! prove its listed key; any other peer is a pairing session and must prove
//! the QR secret while a pairing slot is open. A pairing session gets no
//! operations: only an explicit Approve adds its device.
// sarah-allow-file(large_file): relay engine keeps handshake, routing and frame dispatch together
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminator_core::remote_relay::Connection;
use terminator_relay_proto::app::{
    DaemonEvent, DaemonMessage, NoticeItem, PhoneOp, PhoneRequest, Response, error_code,
};
use terminator_relay_proto::control::{ControlFrame, PairingSlot, devices_frame, signed_hello};
use terminator_relay_proto::frame::{DataFrame, FrameKind};
use terminator_relay_proto::keys::b64;
use terminator_relay_proto::pairing::PairingSecret;
use terminator_relay_proto::session::{DaemonHandshake, Expect, MAX_PLAINTEXT, Transport};

mod notices;
mod pairing;
mod remote;
mod swarm_push;

use super::identity::Identity;
use super::ops::{self, Host};
use super::{Command, Service};
use crate::server::relock;

/// Notices are read at most this often.
const NOTICES_EVERY_MS: u64 = 1_000;
/// Relay control-frame budget is 60 per 10 s. Push frames stop at 45 so
/// device-list, pairing and close frames always have headroom.
const CONTROL_WINDOW: Duration = Duration::from_secs(10);
const PUSH_CONTROL_LIMIT: usize = 45;
const TOTAL_CONTROL_LIMIT: usize = 60;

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
    /// Wrong approval codes tried for this slot.
    tries: u8,
}

/// A deferred notice operation waiting for its final writer response.
struct DeferredNotice {
    lease: Option<super::limits::NoticeLease>,
    kind: super::limits::NoticeOp,
    notice: String,
    device: String,
}

pub(super) struct Engine {
    identity: Arc<Identity>,
    peers: HashMap<[u8; 16], Peer>,
    pairing: Option<PairingRun>,
    /// The relay accepted our hello on this socket.
    ready: bool,
    sent_version: Option<u64>,
    /// The device list version was bumped for this connection.
    bumped_version: bool,
    /// The relay accepts the versioned pairing close frame.
    relay_pairing_versioned: bool,
    /// The pairing slot or close frame waiting for control budget.
    pending_pairing: Option<PairingSlot>,
    notices: Option<Vec<NoticeItem>>,
    notices_at: u64,
    pushed_notices: VecDeque<String>,
    /// Pushes waiting for control-frame budget, one latest notice per device.
    pending_pushes: VecDeque<notices::QueuedPush>,
    /// Swarm boards already pushed about (`swarm_push`).
    swarm_watch: swarm_push::Watch,
    /// Signed swarm write counters per Noise session.
    swarm_ctrs: crate::relay::swarm::Counters,
    /// Deferred notice operations waiting for their final response.
    deferred_notices: HashMap<([u8; 16], u64), DeferredNotice>,
    /// Times of control frames sent while ready (for the relay budget).
    control_times: VecDeque<Instant>,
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
            bumped_version: false,
            relay_pairing_versioned: false,
            pending_pairing: None,
            notices: None,
            notices_at: 0,
            pushed_notices: VecDeque::new(),
            pending_pushes: VecDeque::new(),
            swarm_watch: swarm_push::Watch::default(),
            swarm_ctrs: crate::relay::swarm::Counters::default(),
            deferred_notices: HashMap::new(),
            control_times: VecDeque::new(),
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

    fn prune_controls(&mut self, now: Instant) {
        while self
            .control_times
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= CONTROL_WINDOW)
        {
            self.control_times.pop_front();
        }
    }

    fn can_send_push(&mut self) -> bool {
        self.prune_controls(Instant::now());
        self.control_times.len() < PUSH_CONTROL_LIMIT
    }

    fn can_send_control(&mut self, critical: bool) -> bool {
        self.prune_controls(Instant::now());
        let limit = if critical {
            TOTAL_CONTROL_LIMIT
        } else {
            PUSH_CONTROL_LIMIT
        };
        !self.ready || self.control_times.len() < limit
    }

    /// Sends one daemon control frame. Critical frames (device list, pairing
    /// slot, close) use the reserved headroom and are not dropped for push
    /// traffic. Returns false when the visible budget refused the frame.
    fn send_control(
        &mut self,
        frame: terminator_relay_proto::Result<ControlFrame>,
        critical: bool,
    ) -> bool {
        let now = Instant::now();
        self.prune_controls(now);
        let limit = if critical {
            TOTAL_CONTROL_LIMIT
        } else {
            PUSH_CONTROL_LIMIT
        };
        if self.ready && self.control_times.len() >= limit {
            return false;
        }
        if let Ok(text) = frame.and_then(|f| f.to_json()) {
            if self.ready {
                self.control_times.push_back(now);
            }
            self.outbox.push(Out::Text(text));
            return true;
        }
        false
    }

    #[cfg(test)]
    pub(crate) fn exhaust_control_budget_for_test(&mut self) {
        let now = Instant::now();
        self.control_times.clear();
        for _ in 0..TOTAL_CONTROL_LIMIT {
            self.control_times.push_back(now);
        }
    }

    #[cfg(test)]
    pub(crate) fn release_control_budget_for_test(&mut self) {
        self.control_times.clear();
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
        self.bumped_version = false;
        self.relay_pairing_versioned = false;
        self.pending_pairing = None;
        self.outbox.clear();
        self.keep_swarm_pushes();
        for (_, pending) in std::mem::take(&mut self.deferred_notices) {
            if let Some(lease) = pending.lease {
                relock(&service.notice_limits).finish(lease, 0);
            }
            relock(&service.audit).record(super::audit::entry(
                &pending.device,
                pending.kind.name(),
                &pending.notice,
                "connection closed",
            ));
        }
        self.control_times.clear();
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
                self.send_control(hello, true);
            }
            ControlFrame::Ok {
                pairing_version, ..
            } => {
                self.ready = true;
                self.relay_pairing_versioned = pairing_version;
                ctx.service.set_connection(Connection::Connected, None);
                self.sync_devices(ctx);
                self.send_slot(ctx);
            }
            ControlFrame::Error {
                code,
                seq: _,
                status,
                reason,
            } => {
                let error = match code {
                    terminator_relay_proto::control::ErrorCode::PushFailed => {
                        let status = status.unwrap_or(0);
                        let reason = reason.unwrap_or_else(|| {
                            if status == 0 {
                                "relay has no APNs key configured".to_owned()
                            } else {
                                "APNs refused the push".to_owned()
                            }
                        });
                        format!("PushFailed: {reason} (APNs status {status})")
                    }
                    _ => format!("The relay refused: {code:?}"),
                };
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
        let out = super::gateway::peer_gone(ctx.host.shared(), peer, super::now_ms());
        self.flush_out(out, None, ctx.service);
        let pairing_peer = self.pairing.as_ref().and_then(|run| run.peer);
        if pairing_peer == Some(peer) {
            self.fail_pairing(ctx.service, "The iPhone went offline");
            self.close_slot(ctx);
        }
    }

    /// The relay says this peer connected again: an older Noise session of
    /// the same id is stale and the streams of it wait for `resume`.
    fn peer_online(&mut self, peer: [u8; 16], ctx: &Ctx<'_>) {
        if self.peers.remove(&peer).is_some() {
            let out = super::gateway::peer_gone(ctx.host.shared(), peer, super::now_ms());
            self.flush_out(out, None, ctx.service);
        }
    }

    fn on_data(&mut self, peer: [u8; 16], body: &[u8], ctx: &Ctx<'_>) {
        ctx.service.refresh_store();
        let msg = Msg { peer, body };
        match self.peers.remove(&peer) {
            None => self.start_handshake(msg, ctx),
            Some(Peer::Handshake(handshake, Role::Device)) => self.device_bind(msg, handshake, ctx),
            Some(Peer::Handshake(handshake, Role::Pairing)) => {
                self.pairing_bind(msg, handshake, ctx);
            }
            Some(Peer::Session(transport, device)) => {
                let mut session = (transport, device);
                let keep = self.on_request(msg, &mut session, ctx);
                if keep {
                    let (transport, device) = session;
                    self.peers.insert(peer, Peer::Session(transport, device));
                } else {
                    // A revoked device's peer is dropped and never reinserted.
                    let out = super::gateway::peer_gone(ctx.host.shared(), peer, super::now_ms());
                    self.flush_out(out, None, ctx.service);
                    self.publish_online(ctx.service);
                }
            }
            // No operations before Approve.
            Some(pending @ Peer::Pending(_)) => {
                self.peers.insert(peer, pending);
            }
        }
    }

    fn start_handshake(&mut self, msg: Msg<'_>, ctx: &Ctx<'_>) {
        let known = relock(&ctx.service.store).find(&b64(&msg.peer)).is_some();
        let pairing = !known && self.pairing.as_ref().is_some_and(|run| run.peer.is_none());
        let role = if known {
            Role::Device
        } else if pairing {
            Role::Pairing
        } else {
            return;
        };
        let Ok((handshake, msg2)) =
            DaemonHandshake::respond(self.room(), msg.body, &self.identity.signer)
        else {
            // A failed pairing handshake leaves the slot open for another phone.
            if role == Role::Pairing
                && let Some(run) = &mut self.pairing
                && run.peer == Some(msg.peer)
            {
                run.peer = None;
            }
            return;
        };
        if role == Role::Pairing
            && let Some(run) = &mut self.pairing
        {
            run.peer = Some(msg.peer);
        }
        self.send_data(msg.peer, msg2);
        self.peers
            .insert(msg.peer, Peer::Handshake(handshake, role));
    }

    /// A paired device: its key must be in the stored list and its id must
    /// be the peer id the relay set.
    fn device_bind(&mut self, msg: Msg<'_>, handshake: DaemonHandshake, ctx: &Ctx<'_>) {
        ctx.service.refresh_store();
        let list = relock(&ctx.service.store).list();
        let Ok((mut transport, bind)) = handshake.read_device_bind(msg.body, Expect::Paired(&list))
        else {
            return;
        };
        if bind.device_id != b64(&msg.peer) {
            return;
        }
        let stored_name = relock(&ctx.service.store)
            .find(&bind.device_id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let h = transport.handshake_hash().to_vec();
        let caller = ops::Caller {
            peer: msg.peer,
            device: &bind.device_id,
            name: &stored_name,
            h: &h,
            room: &self.identity.room_id,
        };
        let items = ops::with_sessions(
            ctx.host
                .notices(ctx.include_text, ctx.terminal, Some(&caller)),
            ctx.terminal,
        );
        let event = DaemonMessage::Event(DaemonEvent::Notices {
            items,
            capabilities: ops::capabilities(ctx.terminal),
        });
        let _ = self.send_message(msg.peer, &mut transport, &event);
        self.peers
            .insert(msg.peer, Peer::Session(transport, bind.device_id));
        self.publish_online(ctx.service);
    }

    /// Handles one request from an established paired session. Returns false
    /// when the device is no longer in the store and its session must drop.
    // sarah-allow(large_function): flat dispatch over paired session request kinds
    fn on_request(
        &mut self,
        msg: Msg<'_>,
        session: &mut (Transport, String),
        ctx: &Ctx<'_>,
    ) -> bool {
        let (transport, device) = session;
        ctx.service.refresh_store();
        let Some(stored) = relock(&ctx.service.store).find(device).cloned() else {
            return false;
        };
        let Ok(plain) = transport.decrypt(msg.body) else {
            return true;
        };
        let request_bytes = plain.len();
        let Some(plain) = self.terminal_message(msg.peer, (transport, device), (plain, ctx)) else {
            return true;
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
                let name = stored.name;
                let h = transport.handshake_hash().to_vec();
                let caller = ops::Caller {
                    peer: msg.peer,
                    device,
                    name: &name,
                    h: &h,
                    room: &self.identity.room_id,
                };
                let notice_op = super::limits::NoticeOp::of(&op);
                let lease = notice_op.and_then(|kind| {
                    relock(&ctx.service.notice_limits).reserve(
                        device,
                        kind,
                        ctx.now_ms,
                        request_bytes,
                    )
                });
                let response = if notice_op.is_some() && lease.is_none() {
                    Response::error(id, error_code::LIMIT)
                } else {
                    ops::answer_from(
                        ctx.host,
                        (id, op.clone()),
                        (ctx.include_text, ctx.terminal),
                        &caller,
                    )
                };
                if response.deferred == Some(true) {
                    if let (Some(kind), Some(lease)) = (notice_op, lease) {
                        let notice = notice_id(&op).to_owned();
                        relock(&ctx.service.audit).record(super::audit::entry(
                            device,
                            kind.name(),
                            &notice,
                            "queued",
                        ));
                        self.deferred_notices.insert(
                            (msg.peer, id),
                            DeferredNotice {
                                lease: Some(lease),
                                kind,
                                notice,
                                device: device.clone(),
                            },
                        );
                    }
                } else {
                    let bytes = DaemonMessage::Response(response.clone())
                        .encode()
                        .map_or(0, |b| b.len());
                    if let (Some(kind), Some(lease)) = (notice_op, lease) {
                        relock(&ctx.service.notice_limits).finish(lease, bytes);
                        record_notice(
                            ctx.service,
                            (device, kind, notice_id(&op)),
                            (&response, bytes),
                        );
                    }
                }
                response
            }
        };
        if response.deferred != Some(true) {
            let _ = self.send_message(msg.peer, transport, &DaemonMessage::Response(response));
        }
        true
    }

    /// Sends a changed device list and ends sessions of removed devices.
    fn sync_devices(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        if !self.bumped_version {
            if let Err(error) = relock(&ctx.service.store).bump_version() {
                ctx.service.set_connection(
                    Connection::Connected,
                    Some(format!("Cannot save device list version: {error:#}")),
                );
                return;
            }
            self.bumped_version = true;
        }
        let list = relock(&ctx.service.store).list();
        if self.sent_version == Some(list.version) {
            return;
        }
        let frame = devices_frame(&self.identity.signer, self.room(), &list);
        if self.send_control(frame, true) {
            self.sent_version = Some(list.version);
        }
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
            self.close_slot(ctx);
        }
        self.sync_devices(ctx);
        self.flush_pairing(ctx);
        if self.ready && ctx.now_ms >= self.notices_at.saturating_add(NOTICES_EVERY_MS) {
            self.notices_at = ctx.now_ms;
            self.check_notices(ctx);
        }
        self.check_swarm(ctx);
        self.drain_pushes(ctx);
        self.persist_swarm(&ctx.service.data);
        relock(&ctx.service.audit).flush(super::now_ms() / 1000);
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

    /// Finishes a deferred notice operation when its final response leaves.
    #[expect(
        clippy::too_many_arguments,
        reason = "deferred completion carries peer, response, bytes and service"
    )]
    pub(super) fn finish_deferred_notice(
        &mut self,
        service: &Service,
        peer: [u8; 16],
        response: &Response,
        bytes: usize,
    ) {
        let Some(pending) = self.deferred_notices.remove(&(peer, response.id)) else {
            return;
        };
        if let Some(lease) = pending.lease {
            relock(&service.notice_limits).finish(lease, bytes);
        }
        record_notice(
            service,
            (&pending.device, pending.kind, &pending.notice),
            (response, bytes),
        );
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

/// Records one answered notice operation. The app sends `list` and `ping`
/// every few seconds: a good answer to them is no event.
fn record_notice(
    service: &Service,
    (device, kind, notice): (&str, super::limits::NoticeOp, &str),
    (response, bytes): (&Response, usize),
) {
    use super::limits::NoticeOp;
    let mut audit = relock(&service.audit);
    if !response.ok {
        let code = response.error.as_deref().unwrap_or("error");
        audit.refuse(super::audit::entry(device, kind.name(), notice, code));
    } else if !matches!(kind, NoticeOp::List | NoticeOp::Ping) {
        let detail = format!("{bytes} bytes");
        audit.record(super::audit::entry(device, kind.name(), notice, &detail));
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

/// The notice id of a notice operation, for the audit line only.
fn notice_id(op: &PhoneOp) -> &str {
    match op {
        PhoneOp::Peek { notice }
        | PhoneOp::Reply { notice, .. }
        | PhoneOp::Dismiss { notice }
        | PhoneOp::Snooze { notice, .. }
        | PhoneOp::Allow { notice, .. }
        | PhoneOp::Deny { notice, .. }
        | PhoneOp::PermissionDetails { notice, .. } => notice,
        PhoneOp::List | PhoneOp::Ping => "",
        _ => "",
    }
}
