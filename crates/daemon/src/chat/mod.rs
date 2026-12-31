//! Native chat (`chat-v1`). The daemon owns each chat, so a reply goes on
//! when the GUI closes. The conversation itself is a Connor thread: when
//! the daemon restarts, the GUI opens it again by its ID. See docs/CHAT.md.

mod parse;
mod runtime;
mod worker;

#[cfg(all(test, unix))]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use terminator_core::Response;
use terminator_core::chat::{ChatRequest, ChatState, ChatStatus, MAX_WAIT_MS, UNKNOWN_CHAT};

use crate::server::{Shared, relock};
use runtime::NewRuntime;
pub(crate) use runtime::Runtime;

/// A chat and the condition that long polls and its worker wait on.
pub(crate) struct Handle {
    /// The chat, and whether the agent closed its output.
    runtime: Mutex<(Runtime, bool)>,
    changed: Condvar,
}

impl Handle {
    fn new(runtime: Runtime) -> Self {
        Self {
            runtime: Mutex::new((runtime, false)),
            changed: Condvar::new(),
        }
    }

    fn update<T>(&self, change: impl FnOnce(&mut Runtime) -> T) -> T {
        let value = change(&mut relock(&self.runtime).0);
        self.changed.notify_all();
        value
    }

    fn read<T>(&self, view: impl FnOnce(&Runtime) -> T) -> T {
        view(&relock(&self.runtime).0)
    }

    fn finish_reading(&self) {
        relock(&self.runtime).1 = true;
        self.changed.notify_all();
    }

    /// Waits until the agent ended or must end.
    fn wait_end(&self) {
        let guard = relock(&self.runtime);
        drop(
            self.changed
                .wait_while(guard, |(r, finished)| !*finished && !r.stopping())
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
    }

    /// What changed after `since`, or `None` after `wait`.
    fn wait_newer(&self, since: u64, wait: Duration) -> Option<ChatState> {
        let guard = relock(&self.runtime);
        let guard: MutexGuard<'_, _> = self
            .changed
            .wait_timeout_while(guard, wait, |(r, _)| r.revision <= since)
            .map_or_else(|poisoned| poisoned.into_inner().0, |(guard, _)| guard);
        (guard.0.revision > since).then(|| guard.0.snapshot(since))
    }
}

/// How to start a chat.
struct Open {
    chat: String,
    project: String,
    folder: PathBuf,
    thread: Option<String>,
    trust: bool,
    program: Option<PathBuf>,
}

type Chats = Mutex<std::collections::HashMap<String, Arc<Handle>>>;

/// The running chat, or a new run of it. A chat that failed starts again
/// with its thread.
fn open(chats: &Chats, open: Open) -> Result<ChatState> {
    let mut chats = relock(chats);
    let old = chats.get(&open.chat);
    if let Some(live) = old
        && live.read(Runtime::usable)
    {
        return Ok(live.update(|r| {
            r.keep();
            r.snapshot(0)
        }));
    }
    let (revision, thread) = old.map_or((0, None), |h| h.read(|r| (r.revision, r.thread.clone())));
    let thread = open.thread.or(thread);
    // Close lets an active reply finish. Hold the registry lock through
    // insertion so concurrent resumes cannot both start Connor.
    if let Some(target) = &thread {
        ensure!(
            !chats.iter().any(|(id, h)| id != &open.chat
                && h.read(|r| r.project == open.project
                    && r.thread.as_ref() == Some(target)
                    && r.usable())),
            "This conversation is still active. Wait for the reply to finish and try again."
        );
    }
    let handle = Arc::new(Handle::new(Runtime::new(NewRuntime {
        chat: open.chat.clone(),
        project: open.project,
        folder: open.folder,
        thread,
        trust: open.trust,
        revision,
    })));
    chats.insert(open.chat, Arc::clone(&handle));
    // A closed chat leaves nothing to read.
    chats.retain(|_, h| h.read(|r| !r.closed()));
    drop(chats);
    let state = handle.read(|r| r.snapshot(0));
    worker::start(handle, open.program);
    Ok(state)
}

impl Shared {
    pub(crate) fn on_chat(&self, request: ChatRequest) -> Result<Response> {
        match request {
            ChatRequest::Open {
                chat,
                project,
                thread,
                trust,
            } => {
                ensure!(!chat.is_empty() && chat.len() <= 128, "Invalid chat ID");
                let folder = relock(&self.state)
                    .projects
                    .iter()
                    .find(|p| p.id == project)
                    .map(|p| p.path.clone())
                    .context("Chat needs a project on this computer")?;
                let state = open(
                    &self.chats,
                    Open {
                        chat,
                        project,
                        folder,
                        thread,
                        trust,
                        program: None,
                    },
                )?;
                return Ok(Response::Chat(Box::new(state)));
            }
            ChatRequest::State {
                chat,
                since,
                wait_ms,
            } => {
                let wait = Duration::from_millis(u64::from(wait_ms.min(MAX_WAIT_MS)));
                return Ok(self
                    .chat(&chat)?
                    .wait_newer(since, wait)
                    .map_or(Response::Unchanged, |s| Response::Chat(Box::new(s))));
            }
            ChatRequest::Send { chat, text } => self.chat(&chat)?.update(|r| r.send(text))?,
            ChatRequest::Answer {
                chat,
                permission,
                option,
            } => self
                .chat(&chat)?
                .update(|r| r.answer(permission, option.as_deref()))?,
            ChatRequest::Cancel { chat } => self.chat(&chat)?.update(Runtime::cancel),
            ChatRequest::Model { chat, value } => {
                self.chat(&chat)?.update(|r| r.select_model(&value))?;
            }
            ChatRequest::Close { chat } => self.chat(&chat)?.update(Runtime::close),
        }
        Ok(Response::Ok)
    }

    fn chat(&self, id: &str) -> Result<Arc<Handle>> {
        relock(&self.chats).get(id).cloned().context(UNKNOWN_CHAT)
    }

    /// Whether an agent writes a reply. An idle chat ends with the daemon:
    /// its conversation is saved.
    pub(crate) fn chats_working(&self) -> bool {
        relock(&self.chats)
            .values()
            .any(|h| h.read(|r| r.status == ChatStatus::Working))
    }
}
