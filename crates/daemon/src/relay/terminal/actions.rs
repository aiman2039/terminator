//! Full control requests: paste, resize, a new terminal and a chat send.
//! Nothing here presses Enter, except a chat send with `submit`.
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use terminator_core::{AgentState, Request};
use terminator_relay_proto::app::{DaemonEvent, error_code};
use terminator_relay_proto::term::{Mode, error_code as term_code};

use super::control::{Origin, Pending};
use super::stream::Body;
use super::{Caller, Env, Hub, host};
use crate::server::{Shared, relock};

/// Pasted and chat bytes per device per minute.
const PASTE_BYTES_PER_MINUTE: usize = 256 * 1024;
const MINUTE_MS: u64 = 60_000;
/// New terminals per device and per daemon per minute.
const CREATES_PER_DEVICE_PER_MINUTE: usize = 5;
const CREATES_PER_DAEMON_PER_MINUTE: usize = 10;
/// Running or queued new terminals per device and per daemon.
const CREATE_PENDING_PER_DEVICE: usize = 2;
const CREATE_PENDING_PER_DAEMON: usize = 4;
/// Waiting requests of the one create worker.
const CREATE_QUEUE: usize = 8;

/// A `term_create` answer from its worker: peer, request id, device, result.
pub(super) type Created = Arc<Mutex<Vec<([u8; 16], u64, String, Result<String, String>)>>>;

struct CreateJob {
    peer: [u8; 16],
    request: u64,
    device: String,
    project: String,
}

/// One worker thread for new terminals, with a bounded queue.
pub(super) struct Creator {
    tx: SyncSender<CreateJob>,
}

#[derive(Default)]
pub(super) struct CreateState {
    creator: Option<Creator>,
    times_device: HashMap<String, VecDeque<u64>>,
    times_all: VecDeque<u64>,
    pending_device: HashMap<String, usize>,
    pending_all: usize,
}

impl CreateState {
    fn prune(&mut self, now_ms: u64) {
        for times in self.times_device.values_mut() {
            while times
                .front()
                .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
            {
                times.pop_front();
            }
        }
        while self
            .times_all
            .front()
            .is_some_and(|at| now_ms.saturating_sub(*at) >= MINUTE_MS)
        {
            self.times_all.pop_front();
        }
    }

    fn allow(&mut self, device: &str, now_ms: u64) -> Result<(), &'static str> {
        self.prune(now_ms);
        let device_times = self.times_device.get(device).map_or(0, VecDeque::len);
        let device_pending = self.pending_device.get(device).copied().unwrap_or(0);
        if device_times >= CREATES_PER_DEVICE_PER_MINUTE
            || self.times_all.len() >= CREATES_PER_DAEMON_PER_MINUTE
            || device_pending >= CREATE_PENDING_PER_DEVICE
            || self.pending_all >= CREATE_PENDING_PER_DAEMON
        {
            return Err(term_code::LIMIT);
        }
        Ok(())
    }

    fn accepted(&mut self, device: &str, now_ms: u64) {
        self.times_device
            .entry(device.to_owned())
            .or_default()
            .push_back(now_ms);
        self.times_all.push_back(now_ms);
        let pending = self.pending_device.entry(device.to_owned()).or_default();
        *pending = pending.saturating_add(1);
        self.pending_all = self.pending_all.saturating_add(1);
    }

    fn finish(&mut self, device: &str) {
        let left = self.pending_device.get_mut(device);
        if let Some(count) = left {
            *count = count.saturating_sub(1);
        }
        self.pending_all = self.pending_all.saturating_sub(1);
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
    fn control_session(&self, caller: Caller<'_>, stream: u32) -> Result<String, &'static str> {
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

    pub(super) fn paste(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (stream, text): (u32, &str),
    ) -> Result<(), &'static str> {
        let session = self.control_session(caller, stream)?;
        let epoch = match self.streams.get(&stream).map(|s| &s.body) {
            Some(Body::Term(term)) if term.tap.is_some() => term.epoch,
            _ => return Err(term_code::FORBIDDEN),
        };
        let runtime = host::live_runtime(env.shared, &session).ok_or(error_code::NOT_FOUND)?;
        let bracketed = relock(&runtime).parser.screen().bracketed_paste();
        let bytes = paste_bytes(text, bracketed);
        self.paste_budget(env, caller.device, bytes.len())?;
        self.enqueue(
            env.shared,
            Pending {
                parts: vec![bytes],
                device: caller.device.to_owned(),
                session: session.clone(),
                expect: None,
                origin: Origin::Term { stream, epoch },
                reserved: false,
            },
        )?;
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
                    t.toggle(env.now_ms)?;
                    if t.tap.is_none() {
                        return Ok(());
                    }
                    t.tap = None;
                    t.pending.clear();
                    t.pending_since = None;
                    t.epoch = t.epoch.saturating_add(1);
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

    /// A new local shell in `project`, made off the relay worker; the
    /// answer comes as a `term_created` event.
    pub(super) fn create(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (id, project): (u64, &str),
    ) -> Result<(), &'static str> {
        let local = relock(&env.shared.state)
            .projects
            .iter()
            .any(|p| p.id == project);
        if !local {
            return Err(error_code::NOT_FOUND);
        }
        self.creates.allow(caller.device, env.now_ms)?;
        if self.creates.creator.is_none() {
            let (tx, rx) = mpsc::sync_channel::<CreateJob>(CREATE_QUEUE);
            let shared = Arc::downgrade(env.shared);
            let created = Arc::clone(&self.created);
            let spawned = std::thread::Builder::new()
                .name("relay-create".into())
                .spawn(move || create_worker(shared, rx, created));
            if spawned.is_err() {
                return Err(term_code::LIMIT);
            }
            self.creates.creator = Some(Creator { tx });
        }
        let job = CreateJob {
            peer: caller.peer,
            request: id,
            device: caller.device.to_owned(),
            project: project.to_owned(),
        };
        let sent = match self
            .creates
            .creator
            .as_ref()
            .map(|creator| creator.tx.try_send(job))
        {
            Some(Ok(())) => Ok(()),
            Some(Err(mpsc::TrySendError::Full(_))) => Err(()),
            Some(Err(mpsc::TrySendError::Disconnected(_))) => {
                self.creates.creator = None;
                Err(())
            }
            None => Err(()),
        };
        if sent.is_err() {
            return Err(term_code::LIMIT);
        }
        self.creates.accepted(caller.device, env.now_ms);
        self.audit(env, caller.device, ("term_create", "", project));
        Ok(())
    }

    /// Sends finished `term_create` answers.
    pub(super) fn tick_created(&mut self) {
        let done = std::mem::take(&mut *relock(&self.created));
        for (peer, request, device, result) in done {
            self.creates.finish(&device);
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
        let bytes = chat_bytes(text, bracketed);
        self.paste_budget(env, caller.device, bytes.len())?;
        let mut parts = vec![bytes];
        if submit {
            parts.push(b"\r".to_vec());
        }
        self.enqueue(
            env.shared,
            Pending {
                parts,
                device: caller.device.to_owned(),
                session: session.clone(),
                expect: Some(state),
                origin: Origin::Chat { stream: chat },
                reserved: false,
            },
        )?;
        let detail = format!(
            "{} bytes{}",
            text.len(),
            if submit { ", submit" } else { "" }
        );
        self.audit(env, caller.device, ("chat_send", &session, &detail));
        Ok(())
    }
}

/// Runs queued new terminals one at a time and keeps each answer.
fn create_worker(shared: Weak<Shared>, rx: mpsc::Receiver<CreateJob>, created: Created) {
    while let Ok(job) = rx.recv() {
        let result = match shared.upgrade() {
            Some(shared) => {
                let request = Request::Create {
                    project: job.project.clone(),
                    cwd: None,
                    file: None,
                    line: None,
                    column: None,
                    editor: false,
                };
                match shared.handle(request) {
                    Ok(terminator_core::Response::Created(session)) => Ok(session.id),
                    Ok(_) => Err("unexpected answer".to_owned()),
                    Err(error) => Err(error.to_string()),
                }
            }
            None => Err("The daemon is closing".to_owned()),
        };
        relock(&created).push((job.peer, job.request, job.device, result));
    }
}
