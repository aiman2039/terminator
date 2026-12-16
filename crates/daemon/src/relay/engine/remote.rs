//! Terminal and chat routing (`remote-terminal-v1`): binary messages and
//! terminal operations go to the hub; its plaintexts are encrypted for
//! each peer here, in the order the hub made them.
use terminator_relay_proto::app::{DaemonMessage, PhoneRequest};
use terminator_relay_proto::session::Transport;
use terminator_relay_proto::term::binary::{self, Kind};

use super::{Ctx, Engine, Peer};
use crate::relay::terminal::{Caller, Env};

fn env<'a>(ctx: &'a Ctx<'_>, room: &'a str) -> Env<'a> {
    Env {
        shared: ctx.host.shared(),
        service: ctx.service,
        enabled: ctx.terminal,
        room,
        now_ms: ctx.now_ms,
    }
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
        let caller = Caller {
            peer,
            device,
            h: &h,
        };
        let env = env(ctx, &self.identity.room_id);
        match binary::kind(&plain) {
            Kind::Json => {}
            Kind::Input => {
                self.hub.input(&env, caller, &plain);
                self.flush_hub(Some((peer, transport)));
                return None;
            }
            Kind::Output | Kind::Unknown => return None,
        }
        let Ok(PhoneRequest { id, op }) = PhoneRequest::decode(&plain) else {
            return Some(plain);
        };
        let Some(response) = self.hub.handle(&env, caller, (id, op)) else {
            return Some(plain);
        };
        self.send_message(peer, transport, &DaemonMessage::Response(response));
        self.flush_hub(Some((peer, transport)));
        None
    }

    /// Ends phone streams on a desktop Stop.
    pub(super) fn stop_streams(&mut self, device: Option<&str>, ctx: &Ctx<'_>) {
        let env = env(ctx, &self.identity.room_id);
        self.hub.stop(&env, device);
        self.flush_hub(None);
    }

    pub(super) fn tick_terminal(&mut self, ctx: &Ctx<'_>) {
        let env = env(ctx, &self.identity.room_id);
        self.hub.tick(&env);
        self.flush_hub(None);
    }

    /// Encrypts the hub's plaintexts. `current` is the session that is out
    /// of the peer map while its request runs.
    fn flush_hub(&mut self, mut current: Option<([u8; 16], &mut Transport)>) {
        for (peer, plain) in self.hub.take_out() {
            let sealed = match current.as_mut() {
                Some((id, transport)) if *id == peer => transport.encrypt(&plain).ok(),
                _ => match self.peers.get_mut(&peer) {
                    Some(Peer::Session(transport, _)) => transport.encrypt(&plain).ok(),
                    _ => None,
                },
            };
            if let Some(sealed) = sealed {
                self.send_data(peer, sealed);
            }
        }
    }
}
