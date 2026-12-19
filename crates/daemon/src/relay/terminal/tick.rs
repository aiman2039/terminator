//! The periodic part: rechecks access, ends parked or dead streams, sends
//! sizes, waiting output and new chat turns, and publishes attachments.
use std::time::Instant;
use terminator_core::remote_relay::{Attachment, Scope};
use terminator_relay_proto::app::DaemonEvent;
use terminator_relay_proto::chat::{ChatTurn, batches, cut};
use terminator_relay_proto::session::MAX_PLAINTEXT;
use terminator_relay_proto::term::{Mode, end_reason, error_code as term_code};

use super::stream::{Body, Chat};
use super::{Env, Hub, PARK_MS, allowed, flow, host};
use crate::relay::chat::wire;
use crate::server::relock;

impl Hub {
    pub(crate) fn tick(&mut self, env: &Env<'_>) {
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for id in ids {
            self.tick_one(env, id);
        }
        self.tick_created();
        self.publish(env);
    }

    fn tick_one(&mut self, env: &Env<'_>, id: u32) {
        let Some(stream) = self.streams.get(&id) else {
            return;
        };
        // A parked stream the phone never confirmed was an open response
        // that did not arrive. Do not hold its device slot for PARK_MS.
        let park_ms = if stream.confirmed {
            PARK_MS
        } else {
            super::UNCONFIRMED_PARK_MS
        };
        if stream
            .parked_ms
            .is_some_and(|at| env.now_ms.saturating_sub(at) >= park_ms)
        {
            self.end(env, id, end_reason::GONE);
            return;
        }
        let need = match &stream.body {
            Body::Term(term) if term.mode == Mode::Control => Scope::Control,
            _ => Scope::View,
        };
        match allowed(env, &stream.device, need) {
            Ok(()) => {}
            Err(term_code::FORBIDDEN) => return self.end(env, id, end_reason::SCOPE),
            Err(_) => return self.end(env, id, end_reason::REVOKED),
        }
        if stream.peer.is_none() {
            return;
        }
        match &stream.body {
            Body::Term(_) => self.tick_term(env, id),
            Body::Chat(_) => self.tick_chat(env, id),
        }
    }

    fn tick_term(&mut self, env: &Env<'_>, id: u32) {
        let Some(stream) = self.streams.get_mut(&id) else {
            return;
        };
        let (Some(peer), Body::Term(term)) = (stream.peer, &mut stream.body) else {
            return;
        };
        let Some(runtime) = host::live_runtime(env.shared, &stream.session) else {
            return self.end(env, id, end_reason::EXITED);
        };
        let size = host::size_of(&runtime);
        let owner = host::owner(size, term.phone_sized);
        let now_size = (size.rows, size.cols, owner);
        let size_event = (term.size != Some(now_size)).then(|| {
            term.size = Some(now_size);
            DaemonEvent::TermSize {
                stream: id,
                rows: size.rows,
                cols: size.cols,
                size_owner: owner.to_owned(),
            }
        });
        let Some(tap) = term.tap.clone() else {
            if let Some(event) = size_event {
                self.event(peer, event);
            }
            return;
        };
        if tap.overflowed() || term.pending.len() > super::tap::TAP_BYTES {
            if let Some(event) = size_event {
                self.event(peer, event);
            }
            let _ = self.resync(env, id);
            return;
        }
        let (waiting, since) = tap.waiting();
        let oldest = term.pending_since.or(since);
        let total = term.pending.len().saturating_add(waiting);
        let mut frames = Vec::new();
        let mut lost = false;
        if flow::due(Instant::now(), (total, oldest), term.last_key) {
            let taken = tap.take();
            lost = taken.overflow;
            term.pending_since = term.pending_since.or(taken.since);
            term.pending.extend_from_slice(&taken.bytes);
            let room = flow::room(term.sent, term.acked).min(term.pending.len());
            if room > 0 {
                let rest = term.pending.split_off(room);
                let send = std::mem::replace(&mut term.pending, rest);
                frames = term.frames(id, &send, (0, 0));
                if term.pending.is_empty() {
                    term.pending_since = None;
                }
            }
        }
        if let Some(event) = size_event {
            self.event(peer, event);
        }
        for frame in frames {
            self.send(peer, frame);
        }
        if lost {
            let _ = self.resync(env, id);
        }
    }

    fn tick_chat(&mut self, env: &Env<'_>, id: u32) {
        let new = self.chats.take(id);
        let Some(stream) = self.streams.get_mut(&id) else {
            return;
        };
        let (Some(peer), Body::Chat(chat)) = (stream.peer, &mut stream.body) else {
            return;
        };
        let state =
            host::agent_state(&relock(&env.shared.state), &stream.session).map(host::state_name);
        let state_changed = chat.agent_state != state;
        chat.agent_state.clone_from(&state);
        let (first, changed) = match new {
            Some((first, turns)) => (first, changed_turns(chat, first, &turns)),
            None => (chat.sent.keys().next().copied().unwrap_or(0), Vec::new()),
        };
        if changed.is_empty() && !state_changed {
            return;
        }
        for event in chat_events(id, changed, first, state) {
            self.event(peer, event);
        }
    }

    /// Writes the open streams into the status and the snapshot.
    pub(crate) fn publish(&mut self, env: &Env<'_>) {
        let attached: Vec<Attachment> = self
            .streams
            .values()
            .filter(|s| s.peer.is_some())
            .map(|s| Attachment {
                device: s.device.clone(),
                name: s.name.clone(),
                session: s.session.clone(),
                mode: s.mode_name().to_owned(),
                since: s.since,
            })
            .collect();
        if attached == self.published {
            return;
        }
        relock(&env.service.view).attached.clone_from(&attached);
        {
            let mut state = relock(&env.shared.state);
            state.phone_attachments.clone_from(&attached);
            state.revision = state.revision.saturating_add(1);
        }
        self.published = attached;
    }
}

/// Turns that are new or changed since the last send; forgets turns the
/// daemon no longer keeps.
fn changed_turns(
    chat: &mut Chat,
    first: u64,
    turns: &[terminator_core::agents::transcript::Turn],
) -> Vec<ChatTurn> {
    chat.sent.retain(|index, _| *index >= first);
    let mut changed = Vec::new();
    for (offset, turn) in turns.iter().enumerate() {
        let index = first.saturating_add(offset as u64);
        let wire = wire(index, turn);
        if chat.sent.get(&index) != Some(&wire) {
            chat.sent.insert(index, wire.clone());
            changed.push(wire);
        }
    }
    changed
}

/// `chat_turns` events for `turns` (at least one event, for a state change).
pub(super) fn chat_events(
    chat: u32,
    turns: Vec<ChatTurn>,
    first: u64,
    agent_state: Option<String>,
) -> Vec<DaemonEvent> {
    let mut groups = batches(turns);
    if groups.is_empty() {
        groups.push(Vec::new());
    }
    groups
        .into_iter()
        .flat_map(|turns| fitted(chat, turns, first, agent_state.clone()))
        .collect()
}

/// `chat_turns` events that each fit one transport message.
fn fitted(
    chat: u32,
    turns: Vec<ChatTurn>,
    first: u64,
    agent_state: Option<String>,
) -> Vec<DaemonEvent> {
    let event = DaemonEvent::ChatTurns {
        chat,
        turns: turns.clone(),
        first,
        agent_state: agent_state.clone(),
    };
    let size = terminator_relay_proto::app::DaemonMessage::Event(event.clone())
        .encode()
        .map_or(usize::MAX, |b| b.len());
    if size <= MAX_PLAINTEXT {
        return vec![event];
    }
    if turns.len() > 1 {
        let mut left = turns;
        let right = left.split_off(left.len() / 2);
        let mut out = fitted(chat, left, first, agent_state.clone());
        out.extend(fitted(chat, right, first, agent_state));
        return out;
    }
    // One turn too large even alone (escaped text): cut it hard.
    turns
        .into_iter()
        .map(|mut turn| {
            const SMALL: usize = 2048;
            for text in [&mut turn.text, &mut turn.unified].into_iter().flatten() {
                *text = cut(text, SMALL);
            }
            if let Some(tool) = &mut turn.tool {
                tool.input_preview = cut(&tool.input_preview, SMALL);
                tool.result_preview = tool.result_preview.as_deref().map(|r| cut(r, SMALL));
            }
            DaemonEvent::ChatTurns {
                chat,
                turns: vec![turn],
                first,
                agent_state: agent_state.clone(),
            }
        })
        .collect()
}
