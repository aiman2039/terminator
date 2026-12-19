//! Notice changes: an unsolicited `notices` event to every session and an
//! encrypted push per device with an APNs token for each new notice.
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, NoticeItem};
use terminator_relay_proto::control::{self, PushRequest, push_frame};
use terminator_relay_proto::keys::unb64_array;
use terminator_relay_proto::push::{self, PushAlert, PushTarget};

use super::{Ctx, Engine, Peer};
use crate::server::relock;

impl Engine {
    pub(super) fn check_notices(&mut self, ctx: &Ctx<'_>) {
        for item in ctx.service.take_push_notices() {
            if self.remember_pushed(&item.id) {
                self.push(&item, ctx);
            }
        }
        let items =
            super::super::ops::with_sessions(ctx.host.notices(ctx.include_text), ctx.terminal);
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

    /// One encrypted push per device with an APNs token.
    pub(super) fn push(&mut self, item: &NoticeItem, ctx: &Ctx<'_>) {
        let alert = PushAlert {
            title: push_title(item),
            body: if ctx.include_text {
                item.text.clone()
            } else {
                None
            },
            notice: item.id.clone(),
        };
        let mut store = relock(&ctx.service.store);
        let targets: Vec<(String, String, String)> = store
            .devices()
            .filter_map(|d| Some((d.id.clone(), d.push_key.clone(), d.apns_token.clone()?)))
            .collect();
        for (device, push_key, apns_token) in targets {
            let Ok(key) = unb64_array::<32>(&push_key) else {
                continue;
            };
            let Ok(seq) = store.next_seq(&device) else {
                continue;
            };
            let target = PushTarget {
                key: &key,
                room_id: self.room(),
                device_id: &device,
            };
            let Ok(payload) = push::seal(target, seq, &alert) else {
                continue;
            };
            let request = PushRequest {
                device,
                apns_token,
                payload,
                seq,
            };
            let frame = push_frame(&self.identity.signer, self.room(), &request);
            self.send_control(frame);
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
