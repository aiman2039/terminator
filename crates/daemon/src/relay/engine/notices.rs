//! Notice changes: an unsolicited `notices` event to every session and an
//! encrypted push per device with an APNs token for each new notice.
//!
//! Push control frames share the relay's 60-frames-per-10-s control budget
//! with device-list and pairing frames. They stop at 45, queue at most one
//! newest notice (and one newest push per swarm board) per device, and merge
//! older pending pushes.
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, NoticeItem};
use terminator_relay_proto::control::{self, PushRequest, push_frame};
use terminator_relay_proto::keys::unb64_array;
use terminator_relay_proto::push::{self, PushAlert, PushTarget, kind};
use zeroize::Zeroizing;

use super::swarm_push::SwarmPush;
use super::{Ctx, Engine, Peer};
use crate::server::relock;

/// What one queued push is about.
#[derive(Clone, Debug)]
pub(super) enum Pending {
    Notice(NoticeItem),
    Swarm(SwarmPush),
}

/// One push waiting for control budget. A newer push of the same device and
/// `group` (`notice` or `board:<id>`) replaces it.
#[derive(Clone, Debug)]
pub(super) struct QueuedPush {
    device: String,
    group: String,
    push: Pending,
}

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
    /// replaces the older pending notice push of that device.
    pub(super) fn push(&mut self, item: &NoticeItem, ctx: &Ctx<'_>) {
        let devices: Vec<String> = relock(&ctx.service.store)
            .devices()
            .filter(|d| d.apns_token.is_some())
            .map(|d| d.id.clone())
            .collect();
        self.queue(devices, "notice", &Pending::Notice(item.clone()));
    }

    /// Queues `push` for `devices`, replacing their pending push of `group`
    /// (pending swarm questions of a board merge instead).
    pub(super) fn queue(&mut self, devices: Vec<String>, group: &str, push: &Pending) {
        for device in devices {
            let mut push = push.clone();
            let older = self
                .pending_pushes
                .iter()
                .position(|queued| queued.device == device && queued.group == group)
                .and_then(|index| self.pending_pushes.remove(index));
            if let (
                Some(QueuedPush {
                    push: Pending::Swarm(older),
                    ..
                }),
                Pending::Swarm(newer),
            ) = (older, &push)
            {
                push = Pending::Swarm(older.merged(newer));
            }
            self.pending_pushes.push_back(QueuedPush {
                device,
                group: group.to_owned(),
                push,
            });
        }
    }

    /// Swarm pushes not sent yet.
    pub(super) fn pending_swarm(&self) -> impl Iterator<Item = &SwarmPush> {
        self.pending_pushes
            .iter()
            .filter_map(|queued| match &queued.push {
                Pending::Swarm(swarm) => Some(swarm),
                Pending::Notice(_) => None,
            })
    }

    /// The socket closed: notice pushes go, swarm pushes wait for the next
    /// connection (their tasks are not recorded as pushed yet).
    pub(super) fn keep_swarm_pushes(&mut self) {
        self.pending_pushes
            .retain(|queued| matches!(queued.push, Pending::Swarm(_)));
    }

    /// Waiting agents of this computer, counted like the app's "Needs you":
    /// one per session. The app cannot match notices without a session
    /// (terminal access off), so each of them counts.
    fn badge(&self) -> u32 {
        let mut sessions = std::collections::HashSet::new();
        let count = self
            .notices
            .iter()
            .flatten()
            .filter(|item| item.state.starts_with("waiting_"))
            .filter(|item| item.session.as_ref().is_none_or(|id| sessions.insert(id)))
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Sends queued pushes while the push share of the control budget
    /// remains. The rest wait for a later tick; old pending pushes merge.
    pub(super) fn drain_pushes(&mut self, ctx: &Ctx<'_>) {
        if !self.ready {
            return;
        }
        while self.can_send_push() {
            let Some(queued) = self.pending_pushes.front().cloned() else {
                return;
            };
            let alert = match &queued.push {
                Pending::Notice(item) => notice_alert(item, ctx.include_text),
                Pending::Swarm(swarm) => swarm.alert(ctx.include_text),
            };
            let alert = PushAlert {
                badge: Some(self.badge()),
                ..alert
            };
            match self.push_one(&queued.device, &alert, ctx) {
                PushOutcome::Sent | PushOutcome::Gone => {
                    self.pending_pushes.pop_front();
                }
                PushOutcome::NoBudget => return,
            }
        }
    }

    /// One encrypted push to one device with an APNs token.
    fn push_one(&mut self, device: &str, alert: &PushAlert, ctx: &Ctx<'_>) -> PushOutcome {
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
        // A body too large to seal is left out rather than losing the push.
        let payload = match push::seal(target, seq, alert) {
            Err(terminator_relay_proto::Error::TooLarge) if alert.body.is_some() => {
                let bare = PushAlert {
                    body: None,
                    ..alert.clone()
                };
                push::seal(target, seq, &bare)
            }
            sealed => sealed,
        };
        let Ok(payload) = payload else {
            return PushOutcome::Gone;
        };
        let collapse = alert
            .thread
            .as_deref()
            .and_then(|thread| push::collapse_id(&key, thread).ok());
        let request = PushRequest {
            device: device.to_owned(),
            apns_token,
            payload,
            seq,
            collapse,
        };
        let frame = push_frame(&self.identity.signer, self.room(), &request);
        if self.send_control(frame, false) {
            PushOutcome::Sent
        } else {
            PushOutcome::NoBudget
        }
    }
}

/// The alert of a notice push: `body` only with the notice-text opt-in. The
/// thread is the terminal session, else the agent in its project.
pub(super) fn notice_alert(item: &NoticeItem, include_text: bool) -> PushAlert {
    let kind = match item.state.as_str() {
        "waiting_input" | "waiting_permission" => Some(kind::NEEDS_YOU),
        "completed" | "failed" => Some(kind::TURN_FINISHED),
        _ => None,
    };
    let thread = item.session.as_ref().map_or_else(
        || format!("agent:{}/{}", item.project, item.agent),
        |session| format!("session:{session}"),
    );
    PushAlert {
        title: push_title(item),
        body: if include_text {
            item.text.clone()
        } else {
            None
        },
        notice: Some(item.id.clone()),
        kind: kind.map(str::to_owned),
        thread: Some(thread),
        session: item.session.clone(),
        ..PushAlert::default()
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
