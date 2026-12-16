//! Phone agent chat (`remote-terminal-v1`): the conversation file the
//! agent CLI writes itself, found only by the provider session id that a
//! hook reported for the terminal (`transcript::source`), read with the
//! Transcript bounds on the relay chat worker thread, only while a phone
//! has the chat open. Display only: never lifecycle, presence or input.
mod worker;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use terminator_core::agents::conversations::Roots;
use terminator_core::agents::transcript::{Agent, Tail, Turn};
use terminator_relay_proto::chat::{ChatTurn, Role, TEXT_BYTES, TOOL_BYTES, ToolInfo, cut};

use crate::server::relock;

/// One open chat.
struct Job {
    agent: Agent,
    id: String,
    folders: Vec<PathBuf>,
    path: Option<PathBuf>,
    /// `None` while the worker reads.
    tail: Option<Tail>,
    last_locate: Option<Instant>,
    /// New turns: the index of the first kept turn and all kept turns.
    out: Option<(u64, Vec<Turn>)>,
}

#[derive(Default)]
struct Inner {
    jobs: Mutex<HashMap<u32, Job>>,
    running: AtomicBool,
    /// Tests point this at fixture folders; `None` reads the user's.
    roots: Mutex<Option<Roots>>,
}

/// The relay chat reader: one worker thread while any chat is open.
#[derive(Clone, Default)]
pub(crate) struct Reader {
    inner: Arc<Inner>,
}

impl Reader {
    pub(crate) fn open(&self, chat: u32, (agent, id): (Agent, String), folders: Vec<PathBuf>) {
        relock(&self.inner.jobs).insert(
            chat,
            Job {
                agent,
                id,
                folders,
                path: None,
                tail: Some(Tail::new(agent)),
                last_locate: None,
                out: None,
            },
        );
        if !self.inner.running.swap(true, Ordering::AcqRel) {
            let inner = Arc::clone(&self.inner);
            let started = std::thread::Builder::new()
                .name("relay-chat".into())
                .spawn(move || worker::run(&inner));
            if started.is_err() {
                self.inner.running.store(false, Ordering::Release);
            }
        }
    }

    pub(crate) fn close(&self, chat: u32) {
        relock(&self.inner.jobs).remove(&chat);
    }

    /// New turns of `chat` since the last call.
    pub(crate) fn take(&self, chat: u32) -> Option<(u64, Vec<Turn>)> {
        relock(&self.inner.jobs).get_mut(&chat)?.out.take()
    }

    #[cfg(test)]
    pub(crate) fn set_roots(&self, roots: Roots) {
        *relock(&self.inner.roots) = Some(roots);
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.inner.running.load(Ordering::Acquire)
    }
}

/// A transcript turn as the phone gets it, cut to the phone bounds.
pub(crate) fn wire(index: u64, turn: &Turn) -> ChatTurn {
    let mut out = ChatTurn {
        index,
        role: Role::Notice,
        text: None,
        tool: None,
        path: None,
        unified: None,
    };
    let text = |t: &str| Some(cut(t, TEXT_BYTES));
    match turn {
        Turn::User(t) => (out.role, out.text) = (Role::User, text(t)),
        Turn::Assistant(t) => (out.role, out.text) = (Role::Assistant, text(t)),
        Turn::Thinking(t) => (out.role, out.text) = (Role::Thinking, text(t)),
        Turn::Notice(t) => out.text = text(t),
        Turn::Diff { path, unified } => {
            out.role = Role::Diff;
            out.path = Some(cut(path, TOOL_BYTES));
            out.unified = text(unified);
        }
        Turn::Tool(tool) => {
            out.role = Role::Tool;
            out.tool = Some(ToolInfo {
                name: cut(&tool.name, TOOL_BYTES),
                summary: cut(&tool.summary, TOOL_BYTES),
                input_preview: cut(&tool.input_preview, TOOL_BYTES),
                result_preview: tool.result_preview.as_deref().map(|r| cut(r, TOOL_BYTES)),
                error: tool.error,
            });
        }
    }
    out
}
