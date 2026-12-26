//! Full control requests: paste, resize and a chat send.
//! Nothing here presses Enter, except a chat send with `submit`.
use terminator_core::AgentState;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::error_code;
use terminator_relay_proto::term::{Mode, error_code as term_code};

use super::control::{Origin, Pending};
use super::stream::Body;
use super::{Caller, Env, Hub, allowed, host};
use crate::server::relock;

/// Pasted and chat bytes per device per minute.
const PASTE_BYTES_PER_MINUTE: usize = 256 * 1024;
const MINUTE_MS: u64 = 60_000;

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

    pub(super) fn paste(
        &mut self,
        env: &Env<'_>,
        caller: Caller<'_>,
        (stream, text): (u32, &str),
    ) -> Result<(), &'static str> {
        allowed(env, caller.device, Scope::Control)?;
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
                permission: None,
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

    /// Types `text` into the chat's agent while its state is still
    /// `seen`; Enter follows only with `submit`. A working agent queues the
    /// message. Enter never goes to a permission prompt, which it could
    /// answer, or to a stopped agent, whose terminal is a shell.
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
        let state = {
            let state = relock(&env.shared.state);
            host::agent_state(&state, &session).filter(|s| {
                host::state_name(*s) == seen && host::chat_state_holds(&state, &session, *s)
            })
        };
        let Some(state) = state else {
            return Err(error_code::STALE);
        };
        if submit && matches!(state, AgentState::WaitingPermission | AgentState::Stopped) {
            return Err(error_code::STALE);
        }
        let runtime = host::live_runtime(env.shared, &session).ok_or(error_code::STALE)?;
        let bracketed = relock(&runtime).parser.screen().bracketed_paste();
        let mut bytes = chat_bytes(text, bracketed);
        if submit {
            bytes.extend_from_slice(b"\r");
        }
        self.paste_budget(env, caller.device, bytes.len())?;
        self.enqueue(
            env.shared,
            Pending {
                parts: vec![bytes],
                device: caller.device.to_owned(),
                session: session.clone(),
                expect: Some(state),
                origin: Origin::Chat { stream: chat },
                reserved: false,
                permission: None,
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
