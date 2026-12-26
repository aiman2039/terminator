//! Terminal and chat routing (`remote-terminal-v1`): binary messages and
//! terminal operations go to the hub; its plaintexts are encrypted for
//! each peer here, in the order the hub made them.
use terminator_relay_proto::app::{DaemonMessage, PhoneOp, PhoneRequest, error_code};
use terminator_relay_proto::session::Transport;
use terminator_relay_proto::term::binary::{self, Kind};

use super::{Ctx, Engine, Peer};
use crate::relay::gateway;
use crate::relay::limits::WorkerOp;
use crate::relay::terminal::Caller;
use crate::server::relock;

/// One review operation or cancel frame decoded from a phone session.
struct ReviewAsk {
    peer: [u8; 16],
    device: String,
    h: Vec<u8>,
    id: u64,
    op: PhoneOp,
}

impl Engine {
    /// Handles typed keys and terminal operations; returns the plaintext
    /// when it is a notice operation for the caller.
    pub(super) fn terminal_message(
        &mut self,
        peer: [u8; 16],
        (transport, device): (&mut Transport, &mut String),
        (plain, ctx): (Vec<u8>, &Ctx<'_>),
    ) -> Option<Vec<u8>> {
        let h = transport.handshake_hash().to_vec();
        let device_name = device.clone();
        let env = (
            ctx.include_text,
            ctx.terminal,
            self.identity.room_id.as_str(),
            ctx.now_ms,
        );
        match binary::kind(&plain) {
            Kind::Json => {}
            Kind::Input => {
                let caller = Caller {
                    peer,
                    device: &device_name,
                    h: &h,
                };
                let out = gateway::input(ctx.host.shared(), caller, env, &plain);
                self.flush_out(out, Some((peer, transport)), ctx.service);
                return None;
            }
            Kind::Output | Kind::Unknown => return None,
        }
        let Ok(PhoneRequest { id, op }) = PhoneRequest::decode(&plain) else {
            return Some(plain);
        };
        if let Some(kind) = WorkerOp::of(&op)
            && !relock(&ctx.service.notice_limits).allow_worker(device, kind, ctx.now_ms)
        {
            self.refuse_request((peer, transport, device), ctx, (id, error_code::LIMIT));
            return None;
        }
        if crate::relay::review::is_review(&op) || matches!(op, PhoneOp::ReviewCancel { .. }) {
            let ask = ReviewAsk {
                peer,
                device: device_name,
                h,
                id,
                op,
            };
            self.review_request(transport, ctx, ask);
            return None;
        }
        let swarm_caller = crate::relay::swarm::WriteCaller {
            device,
            h: &h,
            room: &self.identity.room_id,
        };
        if let Some(response) = crate::relay::swarm::handle(
            ctx.host.shared(),
            (swarm_caller, &mut self.swarm_ctrs),
            ctx.terminal,
            (id, &op),
        ) {
            let _ = self.send_message(peer, transport, &DaemonMessage::Response(response));
            return None;
        }
        let caller = Caller {
            peer,
            device: &device_name,
            h: &h,
        };
        let Some(reply) = gateway::terminal_op(ctx.host.shared(), caller, env, (id, op)) else {
            return Some(plain);
        };
        if let Some(response) = reply.response {
            let _ = self.send_message(peer, transport, &DaemonMessage::Response(response));
        }
        self.flush_out(reply.out, Some((peer, transport)), ctx.service);
        None
    }

    /// Records one refused request and answers it with `code`.
    fn refuse_request(
        &mut self,
        (peer, transport, device): ([u8; 16], &mut Transport, &str),
        ctx: &Ctx<'_>,
        (id, code): (u64, &str),
    ) {
        crate::relay::review::record_refusal(ctx.host.shared(), device, code);
        let message =
            DaemonMessage::Response(terminator_relay_proto::app::Response::error(id, code));
        let _ = self.send_message(peer, transport, &message);
    }

    /// Handles a review operation or cancel on the relay worker thread.
    fn review_request(&mut self, transport: &mut Transport, ctx: &Ctx<'_>, ask: ReviewAsk) {
        let ReviewAsk {
            peer,
            device,
            h,
            id,
            op,
        } = ask;
        if let PhoneOp::ReviewCancel { request } = &op {
            if let Err(code) = crate::relay::review::access_scope(ctx.host.shared(), &device) {
                self.refuse_request((peer, transport, &device), ctx, (id, code));
                return;
            }
            ctx.service.review.cancel(peer, &h, *request);
            gateway::review_cancel(ctx.host.shared(), peer, &h, *request);
            let message = DaemonMessage::Response(terminator_relay_proto::app::Response::ok(id));
            let _ = self.send_message(peer, transport, &message);
            return;
        }
        let now = if ctx.now_ms == 0 {
            crate::relay::now_ms()
        } else {
            ctx.now_ms
        };
        let job = crate::relay::review::worker::Job {
            shared: std::sync::Arc::downgrade(ctx.host.shared()),
            peer,
            device,
            h,
            include_text: ctx.include_text,
            terminal: false,
            cross_generation: false,
            room: self.identity.room_id.clone(),
            now_ms: now,
            deadline_ms: crate::relay::review::worker::deadline_from(now),
            id,
            op,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        match ctx.service.review.submit(job, now) {
            Ok(()) => self.busy = true,
            Err(code) => {
                let message =
                    DaemonMessage::Response(terminator_relay_proto::app::Response::error(id, code));
                let _ = self.send_message(peer, transport, &message);
            }
        }
    }

    /// Sends finished review answers to the phone session that asked.
    pub(super) fn tick_review(&mut self, ctx: &Ctx<'_>) {
        for item in ctx.service.review.take_done() {
            let Some(Peer::Session(mut transport, device)) = self.peers.remove(&item.peer) else {
                continue;
            };
            if transport.handshake_hash() == item.h.as_slice() {
                let _ = self.send_message(
                    item.peer,
                    &mut transport,
                    &DaemonMessage::Response(item.response),
                );
            }
            self.peers
                .insert(item.peer, Peer::Session(transport, device));
        }
        self.busy |= ctx.service.review.busy();
    }

    /// Ends phone streams on a desktop Stop.
    pub(super) fn stop_streams(&mut self, device: Option<&str>, ctx: &Ctx<'_>) {
        let out = gateway::stop(
            ctx.host.shared(),
            device,
            (
                ctx.include_text,
                ctx.terminal,
                self.identity.room_id.as_str(),
                ctx.now_ms,
            ),
        );
        self.flush_out(out, None, ctx.service);
    }

    pub(super) fn tick_terminal(&mut self, ctx: &Ctx<'_>) {
        let (out, busy) = gateway::tick(
            ctx.host.shared(),
            (
                ctx.include_text,
                ctx.terminal,
                self.identity.room_id.as_str(),
                ctx.now_ms,
            ),
        );
        self.busy = busy;
        self.flush_out(out, None, ctx.service);
    }

    /// Encrypts gateway plaintexts. `current` is the session that is out of
    /// the peer map while its request runs.
    pub(super) fn flush_out(
        &mut self,
        out: Vec<terminator_core::remote_relay::GatewayOut>,
        mut current: Option<([u8; 16], &mut Transport)>,
        service: &crate::relay::Service,
    ) {
        for item in out {
            let peer = item.peer;
            if !self.deferred_notices.is_empty()
                && binary::kind(&item.plain) == Kind::Json
                && let Ok(DaemonMessage::Response(response)) = DaemonMessage::decode(&item.plain)
                && self.deferred_notices.contains_key(&(peer, response.id))
            {
                self.finish_deferred_notice(service, peer, &response, item.plain.len());
            }
            let sealed = match current.as_mut() {
                Some((id, transport)) if *id == peer => transport.encrypt(&item.plain).ok(),
                _ => match self.peers.get_mut(&peer) {
                    Some(Peer::Session(transport, _)) => transport.encrypt(&item.plain).ok(),
                    _ => None,
                },
            };
            if let Some(sealed) = sealed {
                self.send_data(peer, sealed);
            }
        }
    }
}
