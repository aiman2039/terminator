//! Opening, resuming and unpausing streams. Every open checks a fresh
//! device signature over the Noise session hash and a growing counter.
// sarah-allow-file(large_file): stream opening and resume checks stay in one flow
use std::sync::Arc;
use terminator_core::SessionKind;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonMessage, Response, error_code};
use terminator_relay_proto::keys::{self, unb64};
use terminator_relay_proto::term::binary::flags;
use terminator_relay_proto::term::{Mode, OpenAuth, Opened, end_reason, error_code as term_code};

use super::stream::{Body, Chat, Stream, Term};
use super::tap::Tap;
use super::{
    CONTROL_RESERVE, Caller, Env, Hub, MINUTE_MS, OPENS_PER_MINUTE, PARK_MS, PER_DAEMON,
    PER_DEVICE, RESUMES_PER_MINUTE, RESUMES_PER_STREAM, RESYNC_COOLDOWN_MS, RESYNCS_PER_MINUTE,
    allowed, host, under_window,
};
use crate::server::relock;

pub(super) struct TermOpen<'a> {
    pub session: &'a str,
    pub mode: Mode,
    pub take: bool,
    pub auth: &'a str,
    pub open_ctr: u64,
}

/// Largest snapshot sent to a phone (`ACK_WINDOW` bytes, UTF-8 and ANSI
/// escape safe).
fn snapshot_limit(snapshot: Vec<u8>) -> Vec<u8> {
    use terminator_relay_proto::term::ACK_WINDOW;
    let max = usize::try_from(ACK_WINDOW).unwrap_or(usize::MAX);
    if snapshot.len() <= max {
        return snapshot;
    }
    let mut start = snapshot.len().saturating_sub(max);
    while start < snapshot.len()
        && matches!(snapshot.get(start), Some(byte) if (byte & 0b1100_0000) == 0b1000_0000)
    {
        start = start.saturating_add(1);
    }
    let start = ansi_safe_start(&snapshot, start);
    snapshot.get(start..).map_or_else(Vec::new, <[u8]>::to_vec)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnsiState {
    Ground,
    Escape,
    EscapeIntermediate,
    Csi,
    String,
    EscapeInString,
}

/// Earliest UTF-8 and ANSI ground-state boundary at or after `min_start`.
/// A cut inside a CSI, OSC or other escape sequence would leave its tail
/// as visible text, so move past that sequence instead.
fn ansi_safe_start(bytes: &[u8], min_start: usize) -> usize {
    let mut state = AnsiState::Ground;
    for (index, byte) in bytes.iter().enumerate() {
        let boundary = index == 0 || (byte & 0b1100_0000) != 0b1000_0000;
        if index >= min_start && state == AnsiState::Ground && boundary {
            return index;
        }
        state = match (state, *byte) {
            (AnsiState::Ground, 0x1b) => AnsiState::Escape,
            (AnsiState::Ground, _) => AnsiState::Ground,
            (AnsiState::Escape, 0x1b) => AnsiState::Escape,
            (AnsiState::Escape, b'[') => AnsiState::Csi,
            (AnsiState::Escape, b']' | b'P' | b'X' | b'^' | b'_') => AnsiState::String,
            (AnsiState::Escape, 0x20..=0x2f) => AnsiState::EscapeIntermediate,
            (AnsiState::Escape, _) => AnsiState::Ground,
            (AnsiState::EscapeIntermediate, 0x20..=0x2f) => AnsiState::EscapeIntermediate,
            (AnsiState::EscapeIntermediate, 0x1b) => AnsiState::Escape,
            (AnsiState::EscapeIntermediate, _) => AnsiState::Ground,
            (AnsiState::Csi, 0x1b) => AnsiState::Escape,
            (AnsiState::Csi, 0x40..=0x7e) => AnsiState::Ground,
            (AnsiState::Csi, _) => AnsiState::Csi,
            (AnsiState::String, 0x07) => AnsiState::Ground,
            (AnsiState::String, 0x1b) => AnsiState::EscapeInString,
            (AnsiState::String, _) => AnsiState::String,
            (AnsiState::EscapeInString, b'\\') => AnsiState::Ground,
            (AnsiState::EscapeInString, 0x1b) => AnsiState::EscapeInString,
            (AnsiState::EscapeInString, _) => AnsiState::String,
        };
    }
    bytes.len()
}

impl Hub {
    /// Checks the signature, the counter and the limits of one open.
    fn check_open(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (auth, sig): (OpenAuth<'_>, &str),
    ) -> Result<(), &'static str> {
        let last = self.ctrs.get(&caller.peer).copied();
        let key = relock(&env.service.store)
            .find(caller.device)
            .and_then(|d| unb64(&d.public_key).ok());
        let signed = key.is_some_and(|key| {
            auth.verify(&key, (env.room, caller.h), sig).is_ok()
                && keys::device_id(&key).is_ok_and(|id| id == caller.device)
        });
        if !signed || last.is_some_and(|last| auth.open_ctr <= last) {
            return Err(term_code::AUTH);
        }
        self.ctrs.insert(caller.peer, auth.open_ctr);
        let opens = self.opens.entry(caller.device.to_owned()).or_default();
        while opens
            .front()
            .is_some_and(|at| env.now_ms.saturating_sub(*at) >= MINUTE_MS)
        {
            opens.pop_front();
        }
        let mine = self
            .streams
            .values()
            .filter(|s| s.device == caller.device)
            .count();
        let control = relock(&env.service.store).scope(caller.device) >= Scope::Control;
        let daemon_cap = if control {
            PER_DAEMON
        } else {
            PER_DAEMON.saturating_sub(CONTROL_RESERVE)
        };
        if opens.len() >= OPENS_PER_MINUTE || mine >= PER_DEVICE || self.streams.len() >= daemon_cap
        {
            return Err(term_code::LIMIT);
        }
        Ok(())
    }

    /// Counts a successful open against the device's per-minute budget.
    fn record_open(&mut self, env: &Env<'_>, device: &str) {
        let opens = self.opens.entry(device.to_owned()).or_default();
        while opens
            .front()
            .is_some_and(|at| env.now_ms.saturating_sub(*at) >= MINUTE_MS)
        {
            opens.pop_front();
        }
        opens.push_back(env.now_ms);
    }

    fn new_stream(
        &mut self,
        caller: Caller<'_>,
        (session, name): (&str, String),
        body: Body,
    ) -> (u32, String) {
        let id = self.allocate_stream_id();
        let resume = keys::b64(&keys::random_bytes::<16>());
        self.streams.insert(
            id,
            Stream {
                device: caller.device.to_owned(),
                name,
                session: session.to_owned(),
                peer: Some(caller.peer),
                parked_ms: None,
                confirmed: false,
                resume: resume.clone(),
                since: crate::relay::now_ms() / 1000,
                body,
            },
        );
        (id, resume)
    }

    fn allocate_stream_id(&mut self) -> u32 {
        if let Some(id) = self.preferred.take()
            && !self.streams.contains_key(&id)
        {
            return id;
        }
        loop {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            if !self.streams.contains_key(&self.next_id) {
                return self.next_id;
            }
        }
    }

    fn device_name(env: &Env<'_>, device: &str) -> String {
        relock(&env.service.store)
            .find(device)
            .map(|d| d.name.clone())
            .unwrap_or_default()
    }

    pub(super) fn open_term(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, request): (u64, &TermOpen<'_>),
    ) -> Response {
        let auth = OpenAuth {
            kind: "term",
            session: request.session,
            mode: request.mode,
            open_ctr: request.open_ctr,
        };
        let opened = self
            .check_open(env, caller, (auth, request.auth))
            .and_then(|()| self.attach_term(env, caller, request));
        match opened {
            Ok(opened) => {
                self.record_open(env, caller.device);
                let mode = request.mode.as_str();
                self.audit(env, caller.device, ("term_open", request.session, mode));
                let mut response = Response::ok(id);
                response.opened = Some(Box::new(opened));
                response
            }
            Err(code) => {
                self.audit(env, caller.device, ("refused", request.session, code));
                Response::error(id, code)
            }
        }
    }

    fn attach_term(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        request: &TermOpen<'_>,
    ) -> Result<Opened, &'static str> {
        let session = relock(&env.shared.state)
            .sessions
            .iter()
            .find(|s| s.id == request.session)
            .map(|s| (s.kind == SessionKind::Editor, s.review))
            .ok_or(error_code::NOT_FOUND)?;
        if session.1 {
            return Err(error_code::NOT_FOUND);
        }
        let editor = session.0;
        if request.mode == Mode::Control {
            if editor {
                return Err(term_code::FORBIDDEN);
            }
            self.claim_control(env, request.session, request.take)?;
        }
        let runtime =
            host::live_runtime(env.shared, request.session).ok_or(error_code::NOT_FOUND)?;
        let tap = Arc::new(Tap::default());
        let snapshot = snapshot_limit(host::snapshot(&runtime, &tap, true));
        let size = host::size_of(&runtime);
        let owner = host::owner(size, false);
        let mut term = Term::new(request.mode, tap);
        term.size = Some((size.rows, size.cols, owner));
        let name = Self::device_name(env, caller.device);
        let body = Body::Term(term);
        let (stream, resume) = self.new_stream(caller, (request.session, name), body);
        if let Some(Body::Term(term)) = self.streams.get_mut(&stream).map(|s| &mut s.body) {
            let flags = (flags::SNAPSHOT_START, flags::SNAPSHOT_END);
            for frame in term.frames(stream, &snapshot, flags) {
                self.out.push((caller.peer, frame));
            }
        }
        Ok(Opened {
            stream,
            resume,
            mode: Some(request.mode),
            rows: size.rows,
            cols: size.cols,
            size_owner: Some(owner.to_owned()),
            agent: None,
        })
    }

    pub(super) fn open_chat(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, session, sig, open_ctr): (u64, &str, &str, u64),
    ) -> Response {
        let auth = OpenAuth {
            kind: "chat",
            session,
            mode: Mode::View,
            open_ctr,
        };
        let opened = self
            .check_open(env, caller, (auth, sig))
            .and_then(|()| self.attach_chat(env, caller, session));
        match opened {
            Ok(opened) => {
                self.record_open(env, caller.device);
                self.audit(env, caller.device, ("chat_open", session, ""));
                let mut response = Response::ok(id);
                response.opened = Some(Box::new(opened));
                response
            }
            Err(code) => {
                self.audit(env, caller.device, ("refused", session, code));
                Response::error(id, code)
            }
        }
    }

    fn attach_chat(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        session: &str,
    ) -> Result<Opened, &'static str> {
        let (source, folders) = {
            let state = relock(&env.shared.state);
            if state.sessions.iter().any(|s| s.id == session && s.review) {
                return Err(error_code::NOT_FOUND);
            }
            if !host::has_chat(&state, session) {
                return Err(term_code::NO_CHAT);
            }
            let source = terminator_core::agents::transcript::source(&state, session)
                .ok()
                .flatten()
                .ok_or(term_code::NO_CHAT)?;
            let folders: Vec<std::path::PathBuf> = state
                .sessions
                .iter()
                .find(|s| s.id == session)
                .and_then(|s| state.projects.iter().find(|p| p.id == s.project_id))
                .map(|p| p.path.clone())
                .into_iter()
                .collect();
            (source, folders)
        };
        let agent = source.0.kind().to_owned();
        let name = Self::device_name(env, caller.device);
        let body = Body::Chat(Chat {
            sent: std::collections::BTreeMap::new(),
            agent_state: None,
        });
        let (stream, resume) = self.new_stream(caller, (session, name), body);
        self.chats.open(stream, source, folders);
        Ok(Opened {
            stream,
            resume,
            mode: Some(Mode::View),
            rows: 0,
            cols: 0,
            size_owner: None,
            agent: Some(agent),
        })
    }

    /// Re-attaches a parked stream of the same device after a reconnect.
    // sarah-allow(large_function): resume verifies signature, ownership and stream state before attaching
    pub(super) fn resume(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, stream, token, last_off): (u64, u32, &str, u64),
    ) -> Response {
        if let Err(response) = self.check_resume_allowed(env, caller, (id, stream)) {
            return response;
        }
        let Some(found_ref) = self.streams.get(&stream) else {
            self.audit(env, caller.device, ("refused", "", "resume"));
            return Response::error(id, error_code::NOT_FOUND);
        };
        let matches = found_ref.device == caller.device
            && crate::relay::codes_match(&found_ref.resume, token);
        let parked = found_ref.parked_ms.is_some();
        let expired = found_ref
            .parked_ms
            .is_some_and(|at| env.now_ms.saturating_sub(at) >= PARK_MS);
        if !matches || !parked || expired {
            self.audit(env, caller.device, ("refused", "", "resume"));
            return Response::error(id, error_code::NOT_FOUND);
        }
        let device_budget = self.resumes.entry(caller.device.to_owned()).or_default();
        let device_times = {
            let mut times = std::mem::take(device_budget);
            let ok = under_window(&mut times, env.now_ms, RESUMES_PER_MINUTE);
            *device_budget = times;
            ok
        };
        let stream_budget = self.resumes_by_stream.entry(stream).or_default();
        let stream_times = {
            let mut times = std::mem::take(stream_budget);
            let ok = under_window(&mut times, env.now_ms, RESUMES_PER_STREAM);
            *stream_budget = times;
            ok
        };
        if !device_times || !stream_times {
            self.audit(env, caller.device, ("refused", "", term_code::LIMIT));
            return Response::error(id, term_code::LIMIT);
        }
        let Some(found) = self.streams.get_mut(&stream) else {
            return Response::error(id, error_code::NOT_FOUND);
        };
        let previous = (found.peer, found.parked_ms, found.confirmed);
        found.peer = Some(caller.peer);
        found.parked_ms = None;
        found.confirmed = true;
        let session = found.session.clone();
        let resume = found.resume.clone();
        let mut opened = Opened {
            stream,
            resume,
            mode: Some(Mode::View),
            rows: 0,
            cols: 0,
            size_owner: None,
            agent: None,
        };
        let mut need_resync = false;
        match &mut found.body {
            Body::Chat(chat) => {
                // The phone replaces turns by index: send all it may lack.
                let turns: Vec<_> = chat.sent.values().cloned().collect();
                let first = chat.sent.keys().next().copied().unwrap_or(0);
                let state = chat.agent_state.clone();
                for event in super::tick::chat_events(stream, turns, first, state) {
                    if let Ok(bytes) = DaemonMessage::Event(event).encode() {
                        self.out.push((caller.peer, bytes));
                    }
                }
            }
            Body::Term(term) => {
                opened.mode = Some(term.mode);
                if let Some((rows, cols, owner)) = term.size {
                    (opened.rows, opened.cols) = (rows, cols);
                    opened.size_owner = Some(owner.to_owned());
                }
                match term.replay_from(stream, last_off) {
                    Some(frames) => {
                        for frame in frames {
                            self.out.push((caller.peer, frame));
                        }
                    }
                    None => need_resync = true,
                }
            }
        }
        if need_resync {
            if let Err(code) = self.resync(env, stream) {
                if let Some(found) = self.streams.get_mut(&stream) {
                    (found.peer, found.parked_ms, found.confirmed) = previous;
                }
                self.audit(env, caller.device, ("refused", "", code));
                return Response::error(id, code);
            }
            if !self.streams.contains_key(&stream) {
                // Resync found no live runtime and ended the stream.
                self.audit(env, caller.device, ("refused", "", error_code::NOT_FOUND));
                return Response::error(id, error_code::NOT_FOUND);
            }
        }
        self.audit(env, caller.device, ("resume", &session, ""));
        let mut response = Response::ok(id);
        response.opened = Some(Box::new(opened));
        response
    }

    /// Re-checks scope and managed policy for a resumed stream. A control
    /// stream needs Full control even when the resume request asks for View.
    fn check_resume_allowed(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, stream): (u64, u32),
    ) -> Result<(), Response> {
        // Only the owning device's resume may end a stream; another
        // device's request falls through to the NOT_FOUND below.
        if !self
            .streams
            .get(&stream)
            .is_some_and(|s| s.device == caller.device)
        {
            return Ok(());
        }
        let need = match self.streams.get(&stream) {
            Some(s) if matches!(&s.body, Body::Term(t) if t.mode == Mode::Control) => {
                Scope::Control
            }
            _ => Scope::View,
        };
        let Err(code) = allowed(env, caller.device, need) else {
            return Ok(());
        };
        let reason = if code == term_code::FORBIDDEN {
            end_reason::SCOPE
        } else {
            end_reason::REVOKED
        };
        self.end(env, stream, reason);
        self.audit(env, caller.device, ("refused", "", code));
        Err(Response::error(
            id,
            if code == error_code::NOT_FOUND {
                code
            } else {
                term_code::FORBIDDEN
            },
        ))
    }

    /// Drops waiting output and sends a fresh snapshot. Rate limited per
    /// stream (cooldown) and per device (per-minute budget).
    pub(super) fn resync(&mut self, env: &Env<'_>, id: u32) -> Result<(), &'static str> {
        let Some((device, session, last_resync)) = self.streams.get(&id).map(|stream| {
            let last = match &stream.body {
                Body::Term(term) => term.last_resync_ms,
                Body::Chat(_) => 0,
            };
            (stream.device.clone(), stream.session.clone(), last)
        }) else {
            return Ok(());
        };
        if last_resync != 0 && env.now_ms.saturating_sub(last_resync) < RESYNC_COOLDOWN_MS {
            return Err(term_code::LIMIT);
        }
        let Some(runtime) = host::live_runtime(env.shared, &session) else {
            self.end(env, id, end_reason::EXITED);
            return Ok(());
        };
        let mut times = std::mem::take(self.resyncs.entry(device.clone()).or_default());
        let ok = under_window(&mut times, env.now_ms, RESYNCS_PER_MINUTE);
        *self.resyncs.entry(device).or_default() = times;
        if !ok {
            return Err(term_code::LIMIT);
        }
        let Some(stream) = self.streams.get_mut(&id) else {
            return Ok(());
        };
        let (Some(peer), Body::Term(term)) = (stream.peer, &mut stream.body) else {
            return Ok(());
        };
        term.last_resync_ms = env.now_ms.max(1);
        let register = term.tap.is_none();
        let tap = Arc::clone(term.tap.get_or_insert_with(Arc::default));
        term.pending.clear();
        term.pending_since = None;
        term.reset_replay();
        let snapshot = snapshot_limit(host::snapshot(&runtime, &tap, register));
        let flags = (flags::SNAPSHOT_START | flags::RESYNC, flags::SNAPSHOT_END);
        for frame in term.frames(id, &snapshot, flags) {
            self.out.push((peer, frame));
        }
        Ok(())
    }

    pub(super) fn unpause(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        stream: u32,
    ) -> Result<(), &'static str> {
        self.owned(caller, stream)?;
        let paused = match self.streams.get_mut(&stream).map(|s| &mut s.body) {
            Some(Body::Term(term)) => {
                term.toggle(env.now_ms)?;
                if term.tap.is_some() {
                    return Ok(());
                }
                term.epoch = term.epoch.saturating_add(1);
                true
            }
            _ => false,
        };
        if paused {
            self.resync(env, stream)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_cut_only_at_utf8_and_ansi_ground_boundaries() {
        let max = usize::try_from(terminator_relay_proto::term::ACK_WINDOW).unwrap();
        // The desired cut lands inside a CSI sequence at index 6.
        for sequence in [&b"\x1b[38;2;1;2;3m"[..], &b"\x1b]0;title\x07"[..]] {
            let mut bytes = sequence.to_vec();
            bytes.resize(max.saturating_add(6), b'x');
            let bounded = snapshot_limit(bytes.clone());
            assert!(bounded.len() <= max);
            assert_eq!(bounded.len(), bytes.len() - sequence.len());
            assert!(bounded.iter().all(|b| *b == b'x'), "no escape tail");
            assert_eq!(bounded.as_slice(), &bytes[sequence.len()..]);
        }
        // Escape-heavy output still keeps a complete sequence boundary.
        let unit = b"\x1b[38;2;1;2;3mX";
        let mut heavy = Vec::new();
        while heavy.len() < max.saturating_add(7) {
            heavy.extend_from_slice(unit);
        }
        heavy.extend_from_slice(b"\x1b[0m");
        let bounded = snapshot_limit(heavy.clone());
        assert!(bounded.len() <= max);
        assert!(std::str::from_utf8(&bounded).is_ok());
        let offset = heavy.len() - bounded.len();
        assert!(offset > 0);
        let starts_clean = bounded.starts_with(b"\x1b") || bounded.starts_with(b"X");
        assert!(starts_clean, "{:?}", &bounded[..8.min(bounded.len())]);
        assert_eq!(bounded.as_slice(), &heavy[offset..]);
    }

    #[test]
    fn snapshots_are_bounded_to_the_ack_window_and_keep_utf8_boundaries() {
        let max = usize::try_from(terminator_relay_proto::term::ACK_WINDOW).unwrap();
        let small = vec![b'a'; 10];
        assert_eq!(snapshot_limit(small.clone()), small);
        let mut large = "é".repeat(max).into_bytes();
        large.extend_from_slice(b"tail");
        let bounded = snapshot_limit(large);
        assert!(bounded.len() <= max);
        assert!(std::str::from_utf8(&bounded).is_ok());
        let huge = vec![b'x'; max.saturating_add(5000)];
        assert_eq!(snapshot_limit(huge).len(), max);
    }
}
