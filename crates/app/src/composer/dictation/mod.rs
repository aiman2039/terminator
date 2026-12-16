//! Offline dictation into the prompt composer's draft. The microphone
//! opens only on an explicit click of the mic button or the bound
//! push-to-talk key while the composer is open. Audio stays in memory
//! (never on disk, never sent anywhere) and recording stops by itself
//! after [`MAX_RECORDING`]. One worker thread runs whisper.cpp; the
//! result goes into the draft at the caret as one undo step. Dictation
//! never pastes, never writes to a PTY and never presses Enter: the user
//! still sends the draft with Paste or Paste and send.
pub(crate) mod capture;
pub(crate) mod model;
pub(crate) mod signal;
mod view;
#[cfg(feature = "dictation")]
mod whisper;
pub(crate) mod worker;

use capture::{Capture, Microphone, SystemMicrophone};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use worker::{Done, Job, Loader, Worker};

/// Recording stops by itself after this long.
pub(crate) const MAX_RECORDING: Duration = Duration::from_mins(2);
/// True when this build has the whisper.cpp engine.
pub(crate) const ENGINE: bool = cfg!(feature = "dictation");

/// Where dictation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Idle,
    /// The microphone is open. `by_key`: the push-to-talk key opened it,
    /// and its release stops it.
    Recording {
        since: Instant,
        by_key: bool,
    },
    Transcribing {
        id: u64,
    },
}

/// What the last model probe found (Settings → Dictation status).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModelState {
    Unknown,
    Missing,
    Found(PathBuf),
}

/// Dictation state (GUI memory only).
pub(crate) struct Dictation {
    pub(crate) phase: Phase,
    /// The composer target the recording belongs to.
    pub(crate) target: String,
    /// The last hint or error, shown under the composer.
    pub(crate) note: Option<String>,
    pub(crate) model: ModelState,
    /// The model choice the last probe was for; `probed` tells whether
    /// one ran.
    probed_for: Option<PathBuf>,
    probed: bool,
    capture: Option<Box<dyn Capture>>,
    microphone: Box<dyn Microphone>,
    loader: Option<Box<dyn Loader>>,
    worker: Option<Worker>,
    next_id: u64,
}

impl Default for Dictation {
    fn default() -> Self {
        Self::new(Box::new(SystemMicrophone), engine())
    }
}

/// The loader of this build.
fn engine() -> Box<dyn Loader> {
    #[cfg(feature = "dictation")]
    return Box::new(whisper::WhisperLoader);
    #[cfg(not(feature = "dictation"))]
    Box::new(worker::NoEngine)
}

impl Dictation {
    pub(crate) fn new(microphone: Box<dyn Microphone>, loader: Box<dyn Loader>) -> Self {
        Self {
            phase: Phase::Idle,
            target: String::new(),
            note: None,
            model: ModelState::Unknown,
            probed_for: None,
            probed: false,
            capture: None,
            microphone,
            loader: Some(loader),
            worker: None,
            next_id: 0,
        }
    }

    pub(crate) fn recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    pub(crate) fn busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// Opens the microphone for `target`. Only an explicit click or the
    /// bound key calls this.
    pub(crate) fn start(&mut self, target: &str, by_key: bool) {
        if self.busy() {
            return;
        }
        match self.microphone.open() {
            Ok(capture) => {
                self.capture = Some(capture);
                target.clone_into(&mut self.target);
                self.note = None;
                self.phase = Phase::Recording {
                    since: Instant::now(),
                    by_key,
                };
            }
            Err(error) => self.note = Some(error),
        }
    }

    /// Closes the microphone and sends what it heard to the worker.
    pub(crate) fn stop(
        &mut self,
        ctx: &eframe::egui::Context,
        chosen: Option<PathBuf>,
        language: &str,
    ) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        let recording = capture.finish();
        self.next_id = self.next_id.wrapping_add(1);
        let id = self.next_id;
        let job = Job::Transcribe {
            id,
            recording,
            chosen,
            language: language.to_owned(),
        };
        if self.send(ctx, job) {
            self.phase = Phase::Transcribing { id };
        } else {
            self.phase = Phase::Idle;
            self.note = Some("The dictation thread did not start.".into());
        }
    }

    /// Esc or a closed composer: the microphone closes and a pending
    /// result is dropped. Nothing is inserted.
    pub(crate) fn cancel(&mut self) {
        self.capture = None;
        self.phase = Phase::Idle;
    }

    /// Asks the worker which model file it would load, once per choice.
    pub(crate) fn probe(&mut self, ctx: &eframe::egui::Context, chosen: Option<PathBuf>) {
        if self.probed && self.probed_for == chosen {
            return;
        }
        self.probed = true;
        self.probed_for.clone_from(&chosen);
        self.send(ctx, Job::Probe { chosen });
    }

    fn send(&mut self, ctx: &eframe::egui::Context, job: Job) -> bool {
        if self.worker.is_none()
            && let Some(loader) = self.loader.take()
        {
            let ctx = ctx.clone();
            self.worker = Worker::spawn(loader, move || ctx.request_repaint()).ok();
        }
        self.worker.as_ref().is_some_and(|worker| worker.send(job))
    }

    /// Takes the worker's results. Returns the text of the current job.
    pub(crate) fn poll(&mut self) -> Option<String> {
        let mut text = None;
        while let Some(done) = self.worker.as_ref().and_then(Worker::try_recv) {
            let pending = match self.phase {
                Phase::Transcribing { id } => Some(id),
                _ => None,
            };
            match done {
                Done::Text { id, text: words } if pending == Some(id) => {
                    self.phase = Phase::Idle;
                    text = Some(words);
                }
                Done::Failed { id, error } if pending == Some(id) => {
                    self.phase = Phase::Idle;
                    self.note = Some(error);
                }
                Done::Probed { model } => {
                    self.model = model.map_or(ModelState::Missing, ModelState::Found);
                }
                Done::Text { .. } | Done::Failed { .. } => {}
            }
        }
        text
    }

    /// Recording time so far.
    pub(crate) fn elapsed(&self) -> Duration {
        match self.phase {
            Phase::Recording { since, .. } => since.elapsed(),
            _ => Duration::ZERO,
        }
    }
}

#[cfg(test)]
mod tests;
