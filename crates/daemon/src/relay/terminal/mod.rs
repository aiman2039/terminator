//! Phone terminal and chat streams (`remote-terminal-v1`).
//!
//! Two opt-ins, both checked on every operation and on every tick: the
//! computer switch and the device scope. Every open needs a fresh device
//! signature bound to the Noise session and a growing counter. Output
//! comes from a bounded tap that never blocks the PTY reader. The hub runs
//! on the relay worker thread only; IPC only queues work for it.
// sarah-allow-file(large_file): phone terminal stream dispatch and checks stay together
mod actions;
pub(crate) mod activity;
mod control;
mod create;
mod flow;
pub(crate) mod host;
mod open;
mod stream;
pub(crate) mod tap;
mod tick;
mod writer;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use terminator_core::remote_relay::{Attachment, GatewayOut, Scope};
use terminator_relay_proto::app::{DaemonEvent, DaemonMessage, PhoneOp, Response, error_code};
use terminator_relay_proto::term::{Mode, end_reason, error_code as term_code};

#[cfg(test)]
pub(crate) use control::Job;
pub(crate) use control::{Origin, Pending, PermissionJob};
#[cfg(test)]
pub(crate) use writer::{test_detach_writer, test_drain_queued, test_write};

use super::Service;
use super::audit;
use super::chat::Reader;
use crate::server::{Shared, relock};
pub(crate) use host::chat_state_holds;
use stream::{Body, Stream};

/// Most streams and chats per device, and per daemon.
const PER_DEVICE: usize = 4;
const PER_DAEMON: usize = 8;
/// Daemon slots only a Full control device may take, so View devices
/// cannot lock a Full control phone out.
const CONTROL_RESERVE: usize = 2;
/// Opens per device per minute.
const OPENS_PER_MINUTE: usize = 10;
/// A disconnected stream waits this long for `resume`.
const PARK_MS: u64 = 120_000;
/// A stream whose open response was never confirmed gets only a short grace.
const UNCONFIRMED_PARK_MS: u64 = 5_000;
/// Resume requests per device per minute.
const RESUMES_PER_MINUTE: usize = 20;
/// Resume requests per stream per minute.
const RESUMES_PER_STREAM: usize = 5;
/// Minimum time between resync snapshots of one stream.
pub(super) const RESYNC_COOLDOWN_MS: u64 = 500;
/// Resync snapshots (snapshot bytes) per device per minute.
const RESYNCS_PER_MINUTE: usize = 20;
const PROJECT_ADDS_PER_DEVICE_PER_MINUTE: usize = 5;
const PROJECT_ADDS_PER_DAEMON_PER_MINUTE: usize = 10;
const MINUTE_MS: u64 = 60_000;

/// What one hub call may use.
pub(crate) struct Env<'a> {
    pub shared: &'a Arc<Shared>,
    pub service: &'a Service,
    /// The computer switch (`Options::terminal`).
    pub enabled: bool,
    /// Notice text allowed for this call (switch and policy).
    pub include_text: bool,
    pub room: &'a str,
    pub now_ms: u64,
    pub deadline_ms: u64,
}

/// The phone that sent a request.
#[derive(Clone, Copy)]
pub(crate) struct Caller<'a> {
    pub peer: [u8; 16],
    pub device: &'a str,
    /// The Noise handshake hash of its session.
    pub h: &'a [u8],
}

#[derive(Default)]
pub(crate) struct Hub {
    streams: BTreeMap<u32, Stream>,
    next_id: u32,
    /// Highest `open_ctr` per Noise session (peer).
    ctrs: HashMap<[u8; 16], u64>,
    /// Open times per device, for the per-minute limit.
    opens: HashMap<String, VecDeque<u64>>,
    /// Resume times per device and per stream, for the per-minute limit.
    resumes: HashMap<String, VecDeque<u64>>,
    resumes_by_stream: HashMap<u32, VecDeque<u64>>,
    /// Resync snapshot times per device.
    resyncs: HashMap<String, VecDeque<u64>>,
    out: Vec<([u8; 16], Vec<u8>)>,
    published: Vec<Attachment>,
    chats: Reader,
    /// One writer thread per session with a controlling stream or a chat send.
    writers: HashMap<String, writer::Writer>,
    next_writer: u64,
    /// Pasted bytes per device: time and size.
    pastes: HashMap<String, VecDeque<(u64, usize)>>,
    /// Desktop size of each session a phone temporarily reflowed.
    saved_sizes: HashMap<String, (u16, u16)>,
    created: create::Created,
    creates: create::CreateState,
    /// Project additions per device and per daemon, per minute.
    project_adds: HashMap<String, VecDeque<u64>>,
    project_adds_all: VecDeque<u64>,
    /// Stream id requested by the active gateway for the next open.
    preferred: Option<u32>,
    /// Desktop Stop epochs; queued writes of an older epoch are cancelled.
    all_stops: u64,
    stops: HashMap<String, u64>,
}

/// Most output messages queued for the next flush; overflow drops the rest
/// (the tap then resyncs when this stream ticks again).
const MAX_OUT: usize = 4096;

impl Drop for Hub {
    fn drop(&mut self) {
        for id in self.streams.keys() {
            self.chats.close(*id);
        }
    }
}

impl Hub {
    /// Any stream or chat exists: the worker polls fast.
    pub(crate) fn active(&self) -> bool {
        !self.streams.is_empty()
    }

    /// The ids of all streams this generation owns.
    pub(crate) fn stream_ids(&self) -> Vec<u32> {
        self.streams.keys().copied().collect()
    }

    /// True when this generation owns `stream`.
    pub(crate) fn has_stream(&self, stream: u32) -> bool {
        self.streams.contains_key(&stream)
    }

    /// True while a visible controlling phone owns the size of `session`.
    pub(crate) fn session_phone_sized(&self, session: &str) -> bool {
        self.streams.values().any(|s| {
            s.session == session
                && s.peer.is_some()
                && matches!(&s.body, Body::Term(t) if t.phone_sized && t.tap.is_some() && t.mode == Mode::Control)
        })
    }

    /// Restores the saved desktop size only when no other visible controller
    /// still owns the size of `session`.
    pub(super) fn restore_desktop_if_unowned(
        &mut self,
        shared: &crate::server::Shared,
        session: &str,
    ) {
        if !self.session_phone_sized(session) {
            self.restore_desktop(shared, session);
        }
    }

    /// Remembers the desktop's requested size while a phone owns the size.
    pub(crate) fn remember_desktop_size(&mut self, session: &str, rows: u16, cols: u16) {
        self.saved_sizes.insert(session.to_owned(), (rows, cols));
    }

    /// Plaintexts to encrypt for each peer, in order.
    pub(crate) fn take_out(&mut self) -> Vec<([u8; 16], Vec<u8>)> {
        std::mem::take(&mut self.out)
    }

    /// Puts frames taken by a notice probe back in front of newer output,
    /// within the bounded outbox. Never evicts frames already in `self.out`.
    pub(crate) fn requeue_out(&mut self, out: Vec<GatewayOut>) {
        let room = MAX_OUT.saturating_sub(self.out.len());
        if room == 0 {
            return;
        }
        let mut prepended: Vec<_> = out
            .into_iter()
            .take(room)
            .map(|o| (o.peer, o.plain))
            .collect();
        if prepended.is_empty() {
            return;
        }
        prepended.append(&mut self.out);
        self.out = prepended;
    }

    #[cfg(test)]
    pub(crate) fn out_len(&self) -> usize {
        self.out.len()
    }

    fn send(&mut self, peer: [u8; 16], plaintext: Vec<u8>) {
        if self.out.len() < MAX_OUT {
            self.out.push((peer, plaintext));
        }
    }

    fn event(&mut self, peer: [u8; 16], event: DaemonEvent) {
        if let Ok(bytes) = DaemonMessage::Event(event).encode() {
            self.send(peer, bytes);
        }
    }

    #[cfg(test)]
    pub(crate) fn chats(&self) -> &Reader {
        &self.chats
    }

    #[cfg(test)]
    pub(crate) fn replay_state(&self, id: u32) -> Option<(u64, u64, usize)> {
        match self.streams.get(&id).map(|stream| &stream.body) {
            Some(Body::Term(term)) => Some((
                term.sent,
                term.acked,
                term.replay.iter().map(|f| f.bytes.len()).sum(),
            )),
            _ => None,
        }
    }

    /// Sets the stream id for the next open; `None` allocates locally.
    pub(crate) fn set_preferred_stream(&mut self, preferred: Option<u32>) {
        self.preferred = preferred.filter(|id| *id != 0);
    }

    /// Answers a terminal or chat operation; `None` for any other op.
    pub(crate) fn handle(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        request: (u64, PhoneOp),
    ) -> Option<Response> {
        let response = self.dispatch_request(env, caller, request);
        self.preferred = None;
        response
    }

    fn dispatch_request(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, op): (u64, PhoneOp),
    ) -> Option<Response> {
        let need = match &op {
            PhoneOp::TermOpen {
                mode: Mode::Control,
                ..
            } => Scope::Control,
            PhoneOp::TermResize { .. }
            | PhoneOp::TermPaste { .. }
            | PhoneOp::TermCreate { .. }
            | PhoneOp::ProjectAdd { .. }
            | PhoneOp::ChatSend { .. } => Scope::Control,
            PhoneOp::HostsInfo
            | PhoneOp::TermOpen { .. }
            | PhoneOp::Resume { .. }
            | PhoneOp::TermAck { .. }
            | PhoneOp::TermPause { .. }
            | PhoneOp::TermUnpause { .. }
            | PhoneOp::TermClose { .. }
            | PhoneOp::ChatOpen { .. }
            | PhoneOp::ChatClose { .. } => Scope::View,
            _ => return None,
        };
        if let Err(code) = allowed(env, caller.device, need) {
            if let PhoneOp::Resume { stream, .. } = &op
                && self
                    .streams
                    .get(stream)
                    .is_some_and(|s| s.device == caller.device)
            {
                let reason = if code == term_code::FORBIDDEN {
                    end_reason::SCOPE
                } else {
                    end_reason::REVOKED
                };
                self.end(env, *stream, reason);
            }
            self.audit(env, caller.device, ("refused", "", code));
            return Some(Response::error(id, code));
        }
        Some(self.dispatch(env, caller, (id, op)))
    }

    fn dispatch(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, op): (u64, PhoneOp),
    ) -> Response {
        let result = match op {
            PhoneOp::HostsInfo => {
                let info = self.hosts_info(env, caller.device);
                return host::hosts_response(id, info);
            }
            PhoneOp::TermOpen {
                session,
                mode,
                take,
                auth,
                open_ctr,
            } => {
                let request = open::TermOpen {
                    session: &session,
                    mode,
                    take,
                    auth: &auth,
                    open_ctr,
                };
                return self.open_term(env, caller, (id, &request));
            }
            PhoneOp::ChatOpen {
                session,
                auth,
                open_ctr,
            } => return self.open_chat(env, caller, (id, &session, &auth, open_ctr)),
            PhoneOp::Resume {
                stream,
                resume,
                last_off,
            } => return self.resume(env, caller, (id, stream, &resume, last_off)),
            PhoneOp::TermAck { stream, off } => self.owned(caller, stream).map(|()| {
                if let Some(Body::Term(term)) = self.streams.get_mut(&stream).map(|s| &mut s.body) {
                    term.ack(off);
                }
            }),
            PhoneOp::TermPause { stream } => self.pause(env, caller, stream),
            PhoneOp::TermUnpause { stream } => self.unpause(env, caller, stream),
            PhoneOp::TermClose { stream } | PhoneOp::ChatClose { chat: stream } => {
                self.owned(caller, stream).map(|()| {
                    self.end(env, stream, end_reason::CLOSED);
                })
            }
            PhoneOp::TermPaste { stream, text } => self.paste(env, caller, (stream, &text)),
            PhoneOp::TermResize { stream, rows, cols } => {
                self.resize(env, caller, (stream, rows, cols))
            }
            PhoneOp::TermCreate { project } => self.create(env, caller, (id, &project)),
            PhoneOp::ProjectAdd { path } => return self.project_add(env, caller, (id, &path)),
            PhoneOp::ChatSend {
                chat,
                text,
                submit,
                state,
            } => self.chat_send(env, caller, (chat, &text, submit, &state)),
            _ => Err(error_code::UNSUPPORTED),
        };
        match result {
            Ok(()) => Response::ok(id),
            Err(code) => Response::error(id, code),
        }
    }

    fn project_add(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, raw): (u64, &str),
    ) -> Response {
        let allowed = under_window(
            self.project_adds
                .entry(caller.device.to_owned())
                .or_default(),
            env.now_ms,
            PROJECT_ADDS_PER_DEVICE_PER_MINUTE,
        ) && under_window(
            &mut self.project_adds_all,
            env.now_ms,
            PROJECT_ADDS_PER_DAEMON_PER_MINUTE,
        );
        if !allowed {
            return Response::error(id, term_code::LIMIT);
        }
        let path = Path::new(raw);
        if !path.is_absolute() {
            return Response::failed(id, error_code::FAILED, "Use an absolute folder path.");
        }
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Response::failed(id, error_code::FAILED, "This path is not a folder.");
            }
            Err(_) => {
                return Response::failed(
                    id,
                    error_code::FAILED,
                    "Folder not found on the computer.",
                );
            }
        }
        let result = env.shared.handle(terminator_core::Request::AddProject {
            path: path.to_path_buf(),
        });
        match result {
            Ok(terminator_core::Response::Ok) => {
                self.audit(env, caller.device, ("project_add", "", ""));
                Response::ok(id)
            }
            Ok(terminator_core::Response::Error(message)) => {
                Response::failed(id, error_code::FAILED, message)
            }
            Ok(_) => Response::failed(
                id,
                error_code::FAILED,
                "The computer could not add the project.",
            ),
            Err(error) => Response::failed(id, error_code::FAILED, error.to_string()),
        }
    }

    fn hosts_info(&self, env: &Env<'_>, device: &str) -> terminator_relay_proto::term::HostsInfo {
        let controllers: Vec<(String, String)> = self
            .streams
            .values()
            .filter(|s| matches!(&s.body, Body::Term(t) if t.mode == Mode::Control))
            .map(|s| (s.session.clone(), s.name.clone()))
            .collect();
        let scope = relock(&env.service.store).scope(device);
        host::hosts_info(env.shared, (scope, env.include_text), &controllers)
    }

    /// The stream exists and belongs to this phone session.
    fn owned(&mut self, caller: Caller<'_>, stream: u32) -> Result<(), &'static str> {
        match self.streams.get_mut(&stream) {
            Some(s) if s.device == caller.device && s.peer == Some(caller.peer) => {
                s.confirmed = true;
                Ok(())
            }
            _ => Err(error_code::NOT_FOUND),
        }
    }

    /// Ends one stream: tells the phone (when connected) and audits it.
    fn end(&mut self, env: &Env<'_>, id: u32, reason: &str) {
        let Some(stream) = self.streams.remove(&id) else {
            return;
        };
        let restore = matches!(&stream.body, Body::Term(t) if t.phone_sized);
        self.chats.close(id);
        if let Some(peer) = stream.peer {
            let event = match stream.body {
                Body::Term(_) => DaemonEvent::TermEnd {
                    stream: id,
                    reason: reason.to_owned(),
                },
                Body::Chat(_) => DaemonEvent::ChatEnd {
                    chat: id,
                    reason: reason.to_owned(),
                },
            };
            self.event(peer, event);
        }
        let event = match stream.body {
            Body::Term(_) => "term_close",
            Body::Chat(_) => "chat_close",
        };
        self.audit(env, &stream.device, (event, &stream.session, reason));
        self.drop_writer(&stream.session);
        if restore {
            self.restore_desktop_if_unowned(env.shared, &stream.session);
        }
    }

    /// Cancels queued writes of one device, or of all.
    pub(crate) fn invalidate(&mut self, device: Option<&str>) {
        match device {
            Some(device) => {
                let epoch = self.stops.entry(device.to_owned()).or_default();
                *epoch = epoch.saturating_add(1);
            }
            None => self.all_stops = self.all_stops.saturating_add(1),
        }
    }

    /// Desktop Stop: ends the streams of one device, or of all.
    pub(crate) fn stop(&mut self, env: &Env<'_>, device: Option<&str>) {
        self.invalidate(device);
        let ids: Vec<u32> = self
            .streams
            .iter()
            .filter(|(_, s)| device.is_none_or(|d| s.device == d))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.end(env, id, end_reason::DESKTOP_STOP);
        }
        self.audit(env, device.unwrap_or_default(), ("stop", "", ""));
    }

    /// The phone's Noise session ended: its streams wait for `resume`.
    pub(crate) fn peer_gone(&mut self, shared: &Arc<Shared>, peer: [u8; 16], now_ms: u64) {
        self.ctrs.remove(&peer);
        self.prune_created(peer);
        self.resumes_by_stream.retain(|_, times| {
            while times
                .front()
                .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
            {
                times.pop_front();
            }
            !times.is_empty()
        });
        let mut restore = Vec::new();
        for stream in self.streams.values_mut() {
            if stream.peer == Some(peer) {
                stream.peer = None;
                stream.parked_ms = Some(now_ms);
                if let Body::Term(t) = &mut stream.body
                    && t.phone_sized
                {
                    t.phone_sized = false;
                    restore.push(stream.session.clone());
                }
            }
        }
        for session in restore {
            self.restore_desktop_if_unowned(shared, &session);
        }
    }

    /// The relay socket closed: every session ended.
    pub(crate) fn all_gone(&mut self, shared: &Arc<Shared>, now_ms: u64) {
        let peers: Vec<[u8; 16]> = self.streams.values().filter_map(|s| s.peer).collect();
        for peer in peers {
            self.peer_gone(shared, peer, now_ms);
        }
        self.ctrs.clear();
        self.out.clear();
        self.prune_created_all();
    }

    fn audit(&self, env: &Env<'_>, device: &str, (event, session, detail): (&str, &str, &str)) {
        let entry = audit::entry(device, event, session, detail);
        let mut audit = relock(&env.service.audit);
        if event == "refused" {
            audit.refuse(entry);
        } else {
            audit.record(entry);
        }
    }
}

/// Counts `now_ms` in a sliding window; `false` at or above `limit`.
fn under_window(times: &mut VecDeque<u64>, now_ms: u64, limit: usize) -> bool {
    while times
        .front()
        .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
    {
        times.pop_front();
    }
    if times.len() >= limit {
        return false;
    }
    times.push_back(now_ms);
    true
}

/// Runs one review operation off the hub mutex with the current access
/// policy. Only policy denials are audited as refused.
pub(crate) fn review_handle(
    env: &Env<'_>,
    caller: Caller<'_>,
    (id, op): (u64, PhoneOp),
) -> Response {
    if let Err(code) = allowed(env, caller.device, Scope::View) {
        relock(&env.service.audit).refuse(audit::entry(caller.device, "refused", "", code));
        return Response::error(id, code);
    }
    super::review::handle(env.shared, id, &op, env.deadline_ms)
        .unwrap_or_else(|| Response::error(id, error_code::UNSUPPORTED))
}

/// The computer switch and the device scope allow `need`.
fn allowed(env: &Env<'_>, device: &str, need: Scope) -> Result<(), &'static str> {
    if !env.enabled || env.service.policy_blocks_terminal() {
        return Err(term_code::FORBIDDEN);
    }
    let store = relock(&env.service.store);
    if store.find(device).is_none() {
        return Err(error_code::NOT_FOUND);
    }
    if store.scope(device) < need {
        return Err(term_code::FORBIDDEN);
    }
    Ok(())
}
