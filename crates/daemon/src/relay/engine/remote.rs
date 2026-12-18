//! Terminal and chat routing (`remote-terminal-v1`): binary messages and
//! terminal operations go to the hub; its plaintexts are encrypted for
//! each peer here, in the order the hub made them.
use terminator_relay_proto::app::{DaemonMessage, PhoneRequest};
use terminator_relay_proto::session::Transport;
use terminator_relay_proto::term::binary::{self, Kind};

use super::{Ctx, Engine, Peer};
use crate::relay::gateway;
use crate::relay::terminal::Caller;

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
        let caller = Caller {
            peer,
            device,
            h: &h,
        };
        let env = (
            ctx.include_text,
            ctx.terminal,
            self.identity.room_id.as_str(),
            ctx.now_ms,
        );
        match binary::kind(&plain) {
            Kind::Json => {}
            Kind::Input => {
                let out = gateway::input(ctx.host.shared(), caller, env, &plain);
                self.flush_out(out, Some((peer, transport)));
                return None;
            }
            Kind::Output | Kind::Unknown => return None,
        }
        let Ok(PhoneRequest { id, op }) = PhoneRequest::decode(&plain) else {
            return Some(plain);
        };
        let Some(reply) = gateway::terminal_op(ctx.host.shared(), caller, env, (id, op)) else {
            return Some(plain);
        };
        if let Some(response) = reply.response {
            self.send_message(peer, transport, &DaemonMessage::Response(response));
        }
        self.flush_out(reply.out, Some((peer, transport)));
        None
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
        self.flush_out(out, None);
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
        self.flush_out(out, None);
    }

    /// Encrypts gateway plaintexts. `current` is the session that is out of
    /// the peer map while its request runs.
    fn flush_out(
        &mut self,
        out: Vec<terminator_core::remote_relay::GatewayOut>,
        mut current: Option<([u8; 16], &mut Transport)>,
    ) {
        for item in out {
            let peer = item.peer;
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
