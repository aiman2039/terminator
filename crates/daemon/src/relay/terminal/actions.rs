//! Full control requests: paste, resize, a new terminal and a chat send.
//! Nothing here presses Enter, except a chat send with `submit`.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use terminator_core::remote_relay::Scope;
use terminator_core::{AgentState, Request};
use terminator_relay_proto::app::{DaemonEvent, error_code};
use terminator_relay_proto::term::{Mode, error_code as term_code};

use super::control::Job;
use super::stream::Body;
use super::{Caller, Env, Hub, allowed, host};
use crate::server::relock;

/// Pasted and chat bytes per device per minute.
const PASTE_BYTES_PER_MINUTE: usize = 256 * 1024;
const MINUTE_MS: u64 = 60_000;
/// New terminals per device and per daemon per minute, active helpers, and
/// results waiting for the next tick.
const CREATES_PER_DEVICE: usize = 5;
const CREATES_PER_DAEMON: usize = 10;
const MAX_ACTIVE_CREATES: usize = 4;
const MAX_DONE_CREATED: usize = 64;

/// A `term_create` answer from its helper thread: peer, request id, result.
pub(super) type CreatedResult = ([u8; 16], u64, Result<String, String>);

#[derive(Default)]
pub(super) struct Created {
    pub(super) done: Mutex<Vec<CreatedResult>>,
    pub(super) active: AtomicUsize,
}

struct ActiveGuard(Arc<Created>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Terminal paste bytes: line breaks become CR like a desktop paste, and
/// the markers wrap it when the program enabled bracketed paste. Trailing
/// line breaks are removed, so a paste never ends with Enter.
pub(super) fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.trim_end_matches(['\n', '\r']);
    let mut paste = text.replace("\r\n", "\r").replace('\n', "\r");
    paste.retain(|c| c != '\x1b' && c != '\x03');
    if bracketed {
        paste.insert_str(0, "\x1b[200~");
        paste.push_str("\x1b[201~");
    }
    paste.into_bytes()
}

/// Chat text like the desktop prompt composer: trailing space removed;
/// without bracketed paste it goes as one line, so no line break is Enter.
pub(super) fn chat_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.trim_end();
    let prompt = if bracketed {
        text.trim_start_matches(['\n', '\r']).to_owned()
    } else {
        text.split(char::is_control)
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
    };
    paste_bytes(&prompt, bracketed)
}

impl Hub {
    /// The session of a controlling terminal stream of this phone.
    fn control_session(&mut self, caller: Caller<'_>, stream: u32) -> Result<String, &'static str> {
        self.owned(caller, stream)?;
        match self.streams.get(&stream) {
            Some(s) if matches!(&s.body, Body::Term(t) if t.mode == Mode::Control) => {
                Ok(s.session.clone())
            }
            Some(_) => Err(term_code::FORBIDDEN),
            None => Err(error_code::NOT_FOUND),
        }
    }

    /// Counts `bytes` against the device's paste budget.
    fn paste_budget(
        &mut self,
        env: &Env<'_>,
        device: &str,
        bytes: usize,
    ) -> Result<(), &'static str> {
        let sent = self.pastes.entry(device.to_owned()).or_default();
        while sent
            .front()
            .is_some_and(|(at, _)| env.now_ms.saturating_sub(*at) >= MINUTE_MS)
        {
            sent.pop_front();
        }
        let used: usize = sent.iter().map(|(_, n)| *n).sum();
        if used.saturating_add(bytes) > PASTE_BYTES_PER_MINUTE {
            return Err(term_code::LIMIT);
        }
        sent.push_back((env.now_ms, bytes));
        Ok(())
    }

    fn queue(&mut self, env: &Env<'_>, session: &str, job: Job) -> Result<(), &'static str> {
        match self.writer(env, session) {
            Some(writer) if writer.send(job) => Ok(()),
            Some(_) => Err(term_code::LIMIT),
            None => Err(error_code::NOT_FOUND),
        }
    }

    pub(super) fn paste(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (stream, text): (u32, &str),
    ) -> Result<(), &'static str> {
        allowed(env, caller.device, Scope::Control)?;
        let session = self.control_session(caller, stream)?;
        let runtime = host::live_runtime(env.shared, &session).ok_or(error_code::NOT_FOUND)?;
        let bracketed = relock(&runtime).parser.screen().bracketed_paste();
        let bytes = paste_bytes(text, bracketed);
        self.paste_budget(env, caller.device, bytes.len())?;
        let job = Job {
            bytes,
            expect: None,
            device: caller.device.to_owned(),
        };
        self.queue(env, &session, job)?;
        self.audit(
            env,
            caller.device,
            ("paste", &session, &text.len().to_string()),
        );
        Ok(())
    }

    /// Reflows a controlled session to the phone: the phone owns the size
    /// while its stream is visible. A desktop size is saved once and
    /// restored when the phone pauses, closes or disconnects.
    pub(super) fn resize(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (stream, rows, cols): (u32, u16, u16),
    ) -> Result<(), &'static str> {
        allowed(env, caller.device, Scope::Control)?;
        let session = self.control_session(caller, stream)?;
        let runtime = host::live_runtime(env.shared, &session).ok_or(error_code::NOT_FOUND)?;
        {
            let mut rt = relock(&runtime);
            if !rt.subscribers.is_empty() && !self.saved_sizes.contains_key(&session) {
                let (old_rows, old_cols) = rt.parser.screen().size();
                self.saved_sizes
                    .insert(session.clone(), (old_rows, old_cols));
            }
            let size = portable_pty::PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            };
            rt.master.resize(size).map_err(|_| error_code::NOT_FOUND)?;
            rt.parser.screen_mut().set_size(rows, cols);
        }
        {
            let mut state = relock(&env.shared.state);
            if let Some(record) = state.sessions.iter_mut().find(|s| s.id == session) {
                (record.rows, record.cols) = (rows, cols);
            }
        }
        if let Some(Body::Term(term)) = self.streams.get_mut(&stream).map(|s| &mut s.body) {
            term.phone_sized = true;
        }
        Ok(())
    }

    /// Hides a stream (a hidden screen or pane switch) and gives the
    /// desktop its saved size back.
    pub(super) fn pause(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        stream: u32,
    ) -> Result<(), &'static str> {
        self.owned(caller, stream)?;
        let shown = match self.streams.get_mut(&stream) {
            Some(s) => match &mut s.body {
                Body::Term(t) => {
                    t.tap = None;
                    t.pending.clear();
                    t.pending_since = None;
                    let sized = t.phone_sized;
                    t.phone_sized = false;
                    Some((s.session.clone(), sized))
                }
                Body::Chat(_) => None,
            },
            None => None,
        };
        let (session, sized) = shown.ok_or(error_code::NOT_FOUND)?;
        if sized {
            self.restore_desktop_if_unowned(env.shared, &session);
        }
        Ok(())
    }

    /// Restores the saved desktop size after a phone-sized stream leaves.
    pub(super) fn restore_desktop(&mut self, shared: &crate::server::Shared, session: &str) {
        for stream in self.streams.values_mut() {
            if stream.session == session
                && let Body::Term(term) = &mut stream.body
            {
                term.phone_sized = false;
                term.size = None;
            }
        }
        let Some((rows, cols)) = self.saved_sizes.remove(session) else {
            return;
        };
        let Some(runtime) = host::live_runtime(shared, session) else {
            return;
        };
        let applied = {
            let mut rt = relock(&runtime);
            if rt.subscribers.is_empty() {
                false
            } else {
                let size = portable_pty::PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                };
                rt.master.resize(size).is_ok() && {
                    rt.parser.screen_mut().set_size(rows, cols);
                    true
                }
            }
        };
        if applied {
            let mut state = relock(&shared.state);
            if let Some(record) = state.sessions.iter_mut().find(|s| s.id == session) {
                (record.rows, record.cols) = (rows, cols);
            }
        }
    }

    fn prune_windows(times: &mut std::collections::VecDeque<u64>, now_ms: u64) {
        while times
            .front()
            .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
        {
            times.pop_front();
        }
    }

    fn create_budget(&mut self, env: &Env<'_>, device: &str) -> Result<(), &'static str> {
        let now = env.now_ms;
        Self::prune_windows(&mut self.creates_total, now);
        for times in self.creates.values_mut() {
            Self::prune_windows(times, now);
        }
        if self.creates_total.len() >= CREATES_PER_DAEMON {
            return Err(term_code::LIMIT);
        }
        let mine = self.creates.entry(device.to_owned()).or_default();
        if mine.len() >= CREATES_PER_DEVICE {
            return Err(term_code::LIMIT);
        }
        self.creates_total.push_back(now);
        mine.push_back(now);
        Ok(())
    }

    /// A new local shell in `project`, made off the relay worker; the
    /// answer comes as a `term_created` event. Limits are checked before
    /// any helper thread is spawned.
    pub(super) fn create(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, project): (u64, &str),
    ) -> Result<(), &'static str> {
        self.create_budget(env, caller.device)?;
        if self.created.active.load(Ordering::Acquire) >= MAX_ACTIVE_CREATES {
            return Err(term_code::LIMIT);
        }
        let local = relock(&env.shared.state)
            .projects
            .iter()
            .any(|p| p.id == project);
        if !local {
            return Err(error_code::NOT_FOUND);
        }
        let shared = Arc::clone(env.shared);
        let created = Arc::clone(&self.created);
        let active = Arc::clone(&self.created);
        active.active.fetch_add(1, Ordering::AcqRel);
        let (peer, project) = (caller.peer, project.to_owned());
        let request = Request::Create {
            project: project.clone(),
            cwd: None,
            file: None,
            line: None,
            column: None,
            editor: false,
        };
        let spawned = std::thread::Builder::new()
            .name("relay-create".into())
            .spawn(move || {
                let _guard = ActiveGuard(Arc::clone(&created));
                let result = match shared.handle(request) {
                    Ok(terminator_core::Response::Created(session)) => Ok(session.id),
                    Ok(_) => Err("unexpected answer".to_owned()),
                    Err(error) => Err(error.to_string()),
                };
                let mut done = relock(&created.done);
                if done.len() < MAX_DONE_CREATED {
                    done.push((peer, id, result));
                }
            });
        if spawned.is_err() {
            active.active.fetch_sub(1, Ordering::AcqRel);
            return Err(term_code::LIMIT);
        }
        self.audit(env, caller.device, ("term_create", "", &project));
        Ok(())
    }

    /// Drops finished `term_create` answers for a disconnected peer.
    pub(super) fn prune_created(&self, peer: [u8; 16]) {
        relock(&self.created.done).retain(|(target, _, _)| *target != peer);
    }

    pub(super) fn prune_created_all(&self) {
        relock(&self.created.done).clear();
    }

    /// Sends finished `term_create` answers.
    pub(super) fn tick_created(&mut self) {
        let done = std::mem::take(&mut *relock(&self.created.done));
        for (peer, request, result) in done {
            let (session, error) = match result {
                Ok(session) => (Some(session), None),
                Err(error) => (None, Some(error)),
            };
            let event = DaemonEvent::TermCreated {
                request,
                session,
                error,
            };
            self.event(peer, event);
        }
    }

    #[cfg(test)]
    pub(crate) fn created_pending(&self) -> usize {
        relock(&self.created.done).len()
    }

    #[cfg(test)]
    pub(crate) fn created_active(&self) -> usize {
        self.created.active.load(Ordering::Acquire)
    }

    /// Types `text` into the chat's agent while its state is still
    /// `seen`; Enter follows only with `submit`, and only when the agent
    /// waits for input or has completed.
    pub(super) fn chat_send(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (chat, text, submit, seen): (u32, &str, bool, &str),
    ) -> Result<(), &'static str> {
        self.owned(caller, chat)?;
        let session = match self.streams.get(&chat) {
            Some(s) if matches!(s.body, Body::Chat(_)) => s.session.clone(),
            _ => return Err(error_code::NOT_FOUND),
        };
        let state = host::agent_state(&relock(&env.shared.state), &session);
        let Some(state) = state.filter(|s| host::state_name(*s) == seen) else {
            return Err(error_code::STALE);
        };
        if submit && !matches!(state, AgentState::WaitingInput | AgentState::Completed) {
            return Err(error_code::STALE);
        }
        let runtime = host::live_runtime(env.shared, &session).ok_or(error_code::STALE)?;
        let bracketed = relock(&runtime).parser.screen().bracketed_paste();
        let mut bytes = chat_bytes(text, bracketed);
        if submit {
            bytes.extend_from_slice(b"\r");
        }
        self.paste_budget(env, caller.device, bytes.len())?;
        let job = Job {
            bytes,
            expect: Some((session.clone(), state)),
            device: caller.device.to_owned(),
        };
        self.queue(env, &session, job)?;
        let detail = format!(
            "{} bytes{}",
            text.len(),
            if submit { ", submit" } else { "" }
        );
        self.audit(env, caller.device, ("chat_send", &session, &detail));
        Ok(())
    }
}
