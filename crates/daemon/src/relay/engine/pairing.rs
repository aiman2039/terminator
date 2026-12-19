//! Pairing on the engine: the slot, the QR proof, Approve and Cancel.
use terminator_core::remote_relay::{Connection, Pairing};
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage};
use terminator_relay_proto::control::{DeviceEntry, PairingSlot, pairing_frame};
use terminator_relay_proto::keys::{self, b64};
use terminator_relay_proto::session::{DaemonHandshake, Expect};

use super::{Command, Ctx, Engine, Msg, PairingRun, Peer};
use crate::relay::Service;
use crate::server::relock;
use zeroize::Zeroizing;

impl Engine {
    /// A pairing phone: it must prove the QR secret. It then waits for an
    /// explicit Approve with the code both sides show.
    pub(super) fn pairing_bind(&mut self, msg: Msg<'_>, handshake: DaemonHandshake, ctx: &Ctx<'_>) {
        let Some(run) = self.pairing.as_mut() else {
            return;
        };
        let sas = handshake.sas();
        if let Ok((transport, bind)) =
            handshake.read_device_bind(msg.body, Expect::Pairing(&run.secret))
        {
            let name = bind.name.unwrap_or_else(|| "iPhone".to_owned());
            run.phone = Some((bind.public_key, name.clone(), sas.clone()));
            let mut view = relock(&ctx.service.view);
            view.pairing = Pairing::Confirm {
                name,
                expires: run.expires_ms / 1000,
            };
            view.approve_sas = Some(sas);
            view.approve_tries = 0;
            drop(view);
            self.peers.insert(msg.peer, Peer::Pending(transport));
        } else {
            self.fail_pairing(ctx.service, "The iPhone did not prove the QR code");
            self.close_slot(ctx);
        }
    }

    /// A request from IPC, run on the worker.
    pub(super) fn command(&mut self, command: Command, ctx: &Ctx<'_>) {
        match command {
            Command::Pair { secret, expires_ms } => {
                self.reject_pending();
                self.pairing = Some(PairingRun {
                    secret,
                    expires_ms,
                    peer: None,
                    phone: None,
                    tries: 0,
                });
                self.send_slot(ctx);
            }
            Command::Approve { code } => self.approve(&code, ctx),
            Command::Cancel => {
                self.reject_pending();
                self.pairing = None;
                relock(&ctx.service.view).approve_sas = None;
                self.close_slot(ctx);
            }
            Command::Stop { device } => self.stop_streams(device.as_deref(), ctx),
            Command::CancelReviewDevice { device } => {
                ctx.service.review.cancel_device(&device);
                crate::relay::gateway::cancel_device_reviews(ctx.host.shared(), &device);
            }
            Command::Note(entry) => relock(&ctx.service.audit).record(entry),
        }
    }

    pub(super) fn approve(&mut self, code: &str, ctx: &Ctx<'_>) {
        let Some(mut run) = self.pairing.take() else {
            return;
        };
        let matched = run
            .phone
            .as_ref()
            .is_some_and(|(_, _, sas)| crate::relay::codes_match(sas, code.trim()))
            && run.peer.is_some();
        if !matched {
            run.tries = run.tries.saturating_add(1);
            if run.tries >= 3 {
                self.fail_pairing(ctx.service, "Too many wrong approval codes");
                self.close_slot(ctx);
            } else {
                self.pairing = Some(run);
            }
            return;
        }
        let Some((peer, (public_key, name, _))) = run.peer.zip(run.phone.clone()) else {
            self.pairing = Some(run);
            return;
        };
        let Some(Peer::Pending(mut transport)) = self.peers.remove(&peer) else {
            self.fail_pairing(ctx.service, "The iPhone went offline");
            return;
        };
        let push_key = Zeroizing::new(keys::random_bytes::<32>());
        let added = DeviceEntry::new(&public_key, &name)
            .map_err(anyhow::Error::from)
            .and_then(|entry| relock(&ctx.service.store).add(entry, ctx.now_ms / 1000, &push_key));
        let Ok(device) = added else {
            self.fail_pairing(ctx.service, "Cannot save the paired iPhone");
            return;
        };
        self.sync_devices(ctx);
        let event = DaemonMessage::Event(DaemonEvent::Paired {
            push_key: b64(&push_key[..]),
        });
        let _ = self.send_message(peer, &mut transport, &event);
        self.close_slot(ctx);
        self.peers.insert(peer, Peer::Session(transport, device));
        let mut view = relock(&ctx.service.view);
        view.pairing = Pairing::Done { name };
        view.approve_sas = None;
        view.approve_tries = 0;
        drop(view);
        self.publish_online(ctx.service);
    }

    /// Tells a phone waiting for Approve that pairing ended.
    pub(super) fn reject_pending(&mut self) {
        let Some(peer) = self.pairing.as_ref().and_then(|run| run.peer) else {
            return;
        };
        if let Some(Peer::Pending(mut transport) | Peer::Session(mut transport, _)) =
            self.peers.remove(&peer)
        {
            let event = DaemonMessage::Event(DaemonEvent::PairingRejected);
            let _ = self.send_message(peer, &mut transport, &event);
        }
    }

    pub(super) fn fail_pairing(&mut self, service: &Service, reason: &str) {
        self.reject_pending();
        self.pairing = None;
        let mut view = relock(&service.view);
        view.pairing = Pairing::Failed {
            reason: reason.to_owned(),
        };
        view.approve_sas = None;
        view.approve_tries = 0;
    }

    /// The open slot, or the closed one.
    pub(super) fn send_slot(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        let open = match &self.pairing {
            Some(run) if run.peer.is_none() => run.secret.token().ok(),
            _ => None,
        };
        let slot = match open {
            Some(token) if self.pairing.is_some() => {
                let token = Zeroizing::new(token);
                PairingSlot::open(&token, self.pairing.as_ref().map_or(0, |r| r.expires_ms))
            }
            _ => PairingSlot::closed(),
        };
        self.pending_pairing = Some(slot);
        self.flush_pairing(ctx);
    }

    pub(super) fn close_slot(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        self.pending_pairing = Some(PairingSlot::closed());
        self.flush_pairing(ctx);
    }

    /// Sends the pending pairing frame when the control budget allows it.
    /// The version advances only after the frame is accepted for sending.
    pub(super) fn flush_pairing(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        let Some(slot) = self.pending_pairing.clone() else {
            return;
        };
        if !self.relay_pairing_versioned && !slot.is_open() {
            // Older relays accept only `{}` or token_hash/expires_ms.
            let frame = pairing_frame(
                &self.identity.signer,
                self.room(),
                &PairingSlot::closed(),
                ctx.now_ms,
            );
            if self.send_control(frame, true) {
                self.pending_pairing = None;
            }
            return;
        }
        if !self.can_send_control(true) {
            return;
        }
        let store = &ctx.service.store;
        let version = relock(store).pairing_version().saturating_add(1);
        if let Err(error) = relock(store).set_pairing_version(version) {
            ctx.service.set_connection(
                Connection::Connected,
                Some(format!("Cannot save pairing version: {error:#}")),
            );
            return;
        }
        let frame = pairing_frame(
            &self.identity.signer,
            self.room(),
            &slot.clone().with_version(version),
            ctx.now_ms,
        );
        if self.send_control(frame, true) {
            self.pending_pairing = None;
        }
    }
}
