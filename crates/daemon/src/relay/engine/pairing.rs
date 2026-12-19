//! Pairing on the engine: the slot, the QR proof, Approve and Cancel.
use terminator_core::remote_relay::Pairing;
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage};
use terminator_relay_proto::control::{DeviceEntry, PairingSlot, pairing_frame};
use terminator_relay_proto::keys::{self, b64};
use terminator_relay_proto::session::{DaemonHandshake, Expect};

use super::{Command, Ctx, Engine, Msg, PairingRun, Peer};
use crate::relay::Service;
use crate::server::relock;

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
            relock(&ctx.service.view).pairing = Pairing::Confirm {
                name,
                sas,
                expires: run.expires_ms / 1000,
            };
            self.peers.insert(msg.peer, Peer::Pending(transport));
        } else {
            self.fail_pairing(ctx.service, "The iPhone did not prove the QR code");
            self.close_slot();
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
                });
                self.send_slot(ctx.now_ms);
            }
            Command::Approve { code } => self.approve(&code, ctx),
            Command::Cancel => {
                self.reject_pending();
                self.pairing = None;
                self.close_slot();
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
        let Some(run) = self.pairing.take() else {
            return;
        };
        let ready = run
            .peer
            .zip(run.phone.clone())
            .filter(|(_, (_, _, sas))| sas == code);
        let Some((peer, (public_key, name, _))) = ready else {
            self.pairing = Some(run);
            return;
        };
        let Some(Peer::Pending(mut transport)) = self.peers.remove(&peer) else {
            self.fail_pairing(ctx.service, "The iPhone went offline");
            return;
        };
        let push_key = keys::random_bytes::<32>();
        let added = DeviceEntry::new(&public_key, &name)
            .map_err(anyhow::Error::from)
            .and_then(|entry| relock(&ctx.service.store).add(entry, ctx.now_ms / 1000, &push_key));
        let Ok(device) = added else {
            self.fail_pairing(ctx.service, "Cannot save the paired iPhone");
            return;
        };
        self.sync_devices(ctx);
        self.close_slot();
        let event = DaemonMessage::Event(DaemonEvent::Paired {
            push_key: b64(&push_key),
        });
        let _ = self.send_message(peer, &mut transport, &event);
        self.peers.insert(peer, Peer::Session(transport, device));
        relock(&ctx.service.view).pairing = Pairing::Done { name };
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
        relock(&service.view).pairing = Pairing::Failed {
            reason: reason.to_owned(),
        };
    }

    /// The open slot, or the closed one.
    pub(super) fn send_slot(&mut self, now_ms: u64) {
        if !self.ready {
            return;
        }
        let slot = match &self.pairing {
            Some(run) if run.peer.is_none() => match run.secret.token() {
                Ok(token) => PairingSlot::open(&token, run.expires_ms),
                Err(_) => PairingSlot::closed(),
            },
            _ => PairingSlot::closed(),
        };
        let frame = pairing_frame(&self.identity.signer, self.room(), &slot, now_ms);
        self.send_control(frame);
    }

    pub(super) fn close_slot(&mut self) {
        if self.ready {
            let frame = pairing_frame(
                &self.identity.signer,
                self.room(),
                &PairingSlot::closed(),
                0,
            );
            self.send_control(frame);
        }
    }
}
