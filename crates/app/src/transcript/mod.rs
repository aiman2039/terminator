//! Transcript: a read-only, chat-style window over one agent terminal's
//! conversation, parsed from the file the agent CLI writes itself (see
//! `terminator_core::agents::transcript`). The file is found only from the
//! provider session id that a hook reported for the terminal; without one
//! the window shows an empty state. A replaceable background read on the
//! GUI services tails the file about once a second, only while the window
//! shows. GUI memory only: the layout JSON does not change. The window
//! never writes to a terminal and never changes agent state: Reply… opens
//! the prompt composer, which sends only on its own explicit click.
mod job;
#[cfg(test)]
mod tests;
mod turns;
mod view;

use crate::App;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use terminator_core::agents::conversations::valid_id;
use terminator_core::agents::transcript::{Agent, Tail, Turn};
use terminator_core::async_service::CancellationToken;

/// The result of one read.
pub(crate) struct Done {
    tail: Tail,
    path: Option<PathBuf>,
    /// The turns, when they may have changed.
    turns: Option<Vec<Turn>>,
    error: Option<String>,
}

type Slot = Arc<Mutex<Option<(u64, Done)>>>;

/// What the window can show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Status {
    /// The agent reported no conversation id (yet).
    #[default]
    NoId,
    /// Only Claude Code and Codex have a transcript file.
    Unsupported(String),
    Locating,
    /// No file has the reported id (yet).
    NotFound,
    Reading,
    Failed(String),
}

/// The Transcript window (GUI memory only).
#[derive(Default)]
pub(crate) struct TranscriptView {
    pub(crate) open: bool,
    /// Terminal session the window belongs to.
    pub(crate) session: String,
    /// Agent and verified provider id of the file.
    pub(crate) source: Option<(Agent, String)>,
    root: Option<PathBuf>,
    generation: u64,
    /// The reader; `None` while a read runs.
    tail: Option<Tail>,
    path: Option<PathBuf>,
    pub(crate) turns: Vec<Turn>,
    pub(crate) status: Status,
    started: Option<Instant>,
    last_poll: Option<Instant>,
    last_locate: Option<Instant>,
    pub(crate) show_thinking: bool,
    /// Scroll to the newest turn on the next paint.
    jump: bool,
    cache: egui_commonmark::CommonMarkCache,
    slot: Slot,
    cancel: Option<CancellationToken>,
}

impl TranscriptView {
    /// Takes a finished read; an older generation is dropped.
    fn take_done(&mut self) {
        let done = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some((generation, done)) = done else {
            return;
        };
        if generation != self.generation {
            return;
        }
        self.cancel = None;
        self.started = None;
        self.tail = Some(done.tail);
        if done.path.is_some() {
            self.path = done.path;
        }
        if let Some(turns) = done.turns {
            self.turns = turns;
        }
        self.status = match (done.error, &self.path) {
            (Some(error), _) => Status::Failed(error),
            (None, Some(_)) => Status::Reading,
            (None, None) => Status::NotFound,
        };
    }

    /// Closes the window and stops a running read.
    pub(crate) fn close(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
        self.open = false;
    }
}

impl App {
    /// The agent and verified conversation id that the newest hook report
    /// of `session` carries. `Err` names an agent without a transcript.
    pub(crate) fn transcript_source(
        &self,
        session: &str,
    ) -> Result<Option<(Agent, String)>, String> {
        let Some(agent) = self
            .state
            .agents
            .iter()
            .filter(|agent| agent.session_id == session)
            .max_by_key(|agent| agent.updated)
        else {
            return Ok(None);
        };
        let Some(kind) = Agent::from_kind(&agent.kind) else {
            return Err(terminator_core::agents::display_name(&agent.kind).to_owned());
        };
        Ok(agent
            .provider_session_id
            .as_deref()
            .filter(|id| valid_id(id))
            .map(|id| (kind, id.to_owned())))
    }

    /// Opens the Transcript window for `session` (an agent terminal).
    pub(crate) fn open_transcript(&mut self, session: &str) {
        let generation = self.transcript.generation.wrapping_add(1);
        let show_thinking = self.transcript.show_thinking;
        self.transcript.close();
        let (source, status) = match self.transcript_source(session) {
            Ok(Some(source)) => (Some(source), Status::Locating),
            Ok(None) => (None, Status::NoId),
            Err(name) => (None, Status::Unsupported(name)),
        };
        self.transcript = TranscriptView {
            open: true,
            session: session.to_owned(),
            tail: source.as_ref().map(|(agent, _)| Tail::new(*agent)),
            source,
            root: self.session_root(session),
            generation,
            status,
            show_thinking,
            jump: true,
            ..TranscriptView::default()
        };
    }

    /// "Transcript" in an agent terminal's pane menu: shown when a hook
    /// reported an agent in it.
    pub(crate) fn transcript_menu_item(&mut self, ui: &mut eframe::egui::Ui, sid: &str) {
        if !self
            .state
            .agents
            .iter()
            .any(|agent| agent.session_id == sid)
        {
            return;
        }
        if crate::appearance::menu_action(ui, true, "Transcript", "FileText").clicked() {
            self.open_transcript(sid);
            ui.close();
        }
    }

    /// Reply…: opens the prompt composer for the window's session. The
    /// composer sends only on its own explicit click.
    pub(crate) fn transcript_reply(&mut self) {
        let session = self.transcript.session.clone();
        self.open_composer_for(session);
    }
}
