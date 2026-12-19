//! Notice changes: an unsolicited `notices` event to every session and an
//! encrypted push per device with an APNs token for each new notice.
//!
//! Push control frames share the relay's 60-frames-per-10-s control budget
//! with device-list and pairing frames. They stop at 45, queue at most one
//! newest notice per device, and merge older pending pushes.
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, NoticeItem};
use terminator_relay_proto::control::{self, PushRequest, push_frame};
use terminator_relay_proto::keys::unb64_array;
use terminator_relay_proto::push::{self, PushAlert, PushTarget};
use zeroize::Zeroizing;

use super::{Ctx, Engine, Peer};
use crate::server::relock;

enum PushOutcome {
    Sent,
    Gone,
    NoBudget,
}

impl Engine {
    pub(super) fn check_notices(&mut self, ctx: &Ctx<'_>) {
        for item in ctx.service.take_push_notices() {
            if self.remember_pushed(&item.id) {
                self.push(&item, ctx);
            }
        }
        let items = super::super::ops::with_sessions(
            ctx.host.notices(ctx.include_text, ctx.terminal, None),
            ctx.terminal,
        );
        if self.notices.as_ref() == Some(&items) {
            return;
        }
        let fresh: Vec<NoticeItem> = match &self.notices {
            Some(old) => items
                .iter()
                .filter(|item| !old.iter().any(|o| o.id == item.id))
                .cloned()
                .collect(),
            // Nothing is pushed for notices that were there at start.
            None => Vec::new(),
        };
        let event = DaemonMessage::Event(DaemonEvent::Notices {
            items: items.clone(),
            capabilities: super::super::ops::capabilities(ctx.terminal),
        });
        let peers: Vec<[u8; 16]> = self.peers.keys().copied().collect();
        for peer in peers {
            if let Some(Peer::Session(mut transport, device)) = self.peers.remove(&peer) {
                let _ = self.send_message(peer, &mut transport, &event);
                self.peers.insert(peer, Peer::Session(transport, device));
            }
        }
        self.notices = Some(items);
        for item in &fresh {
            if self.remember_pushed(&item.id) {
                self.push(item, ctx);
            }
        }
    }

    fn remember_pushed(&mut self, id: &str) -> bool {
        if self.pushed_notices.iter().any(|known| known == id) {
            return false;
        }
        if self.pushed_notices.len() >= 1024 {
            self.pushed_notices.pop_front();
        }
        self.pushed_notices.push_back(id.to_owned());
        true
    }

    /// Queues `item` for every device with an APNs token. A newer notice
    /// replaces the older pending push of that device.
    pub(super) fn push(&mut self, item: &NoticeItem, ctx: &Ctx<'_>) {
        let devices: Vec<String> = relock(&ctx.service.store)
            .devices()
            .filter(|d| d.apns_token.is_some())
            .map(|d| d.id.clone())
            .collect();
        for device in devices {
            self.pending_pushes
                .retain(|(pending, _)| *pending != device);
            self.pending_pushes.push_back((device, item.clone()));
        }
    }

    /// Sends queued pushes while the push share of the control budget
    /// remains. The rest wait for a later tick; old pending pushes merge.
    pub(super) fn drain_pushes(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        while self.can_send_push() {
            let Some((device, item)) = self.pending_pushes.front().cloned() else {
                return;
            };
            match self.push_one(&device, &item, ctx) {
                PushOutcome::Sent | PushOutcome::Gone => {
                    self.pending_pushes.pop_front();
                }
                PushOutcome::NoBudget => return,
            }
        }
    }

    /// One encrypted push per device with an APNs token.
    fn push_one(&mut self, device: &str, item: &NoticeItem, ctx: &Ctx<'_>) -> PushOutcome {
        let alert = PushAlert {
            title: push_title(item),
            body: if ctx.include_text {
                item.text.clone()
            } else {
                None
            },
            notice: item.id.clone(),
        };
        let (key, apns_token) = {
            let store = relock(&ctx.service.store);
            let Some(found) = store.find(device) else {
                return PushOutcome::Gone;
            };
            let Some(token) = found.apns_token.clone() else {
                return PushOutcome::Gone;
            };
            (found.push_key.clone(), token)
        };
        let Ok(key) = unb64_array::<32>(&key) else {
            return PushOutcome::Gone;
        };
        let key = Zeroizing::new(key);
        let Ok(seq) = relock(&ctx.service.store).next_seq(device) else {
            return PushOutcome::Gone;
        };
        let target = PushTarget {
            key: &key,
            room_id: self.room(),
            device_id: device,
        };
        let Ok(payload) = push::seal(target, seq, &alert) else {
            return PushOutcome::Gone;
        };
        let request = PushRequest {
            device: device.to_owned(),
            apns_token,
            payload,
            seq,
        };
        let frame = push_frame(&self.identity.signer, self.room(), &request);
        if self.send_control(frame, false) {
            PushOutcome::Sent
        } else {
            PushOutcome::NoBudget
        }
    }
}

fn push_title(item: &NoticeItem) -> String {
    let state = item.state.replace('_', " ");
    let title = match item.project.as_str() {
        "" => format!("{}: {state}", item.agent),
        project => format!("{} in {project}: {state}", item.agent),
    };
    control::clean_device_name(&title)
}
