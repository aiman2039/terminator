//! The one transcription thread. The GUI thread sends recordings over a
//! channel and never calls whisper. The model loads on the first job and
//! unloads after [`IDLE_UNLOAD`] without a job.
use super::capture::Recording;
use super::model;
use super::signal::{WHISPER_RATE, gate, sanitize, to_whisper_rate};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// A loaded model drops after this long without a job.
pub(crate) const IDLE_UNLOAD: Duration = Duration::from_mins(5);

/// Speech to text with a loaded model.
pub(crate) trait Transcriber {
    fn transcribe(&mut self, audio: &[f32], language: &str) -> Result<String, String>;
}

/// Loads a model file. The whisper loader needs the `dictation` feature.
pub(crate) trait Loader: Send {
    fn load(&self, path: &Path) -> Result<Box<dyn Transcriber>, String>;
}

pub(crate) enum Job {
    Transcribe {
        id: u64,
        recording: Recording,
        chosen: Option<PathBuf>,
        language: String,
    },
    /// Finds the model file for Settings; loads nothing.
    Probe { chosen: Option<PathBuf> },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Done {
    Text { id: u64, text: String },
    Failed { id: u64, error: String },
    Probed { model: Option<PathBuf> },
}

/// The handle the GUI keeps. Dropping it ends the thread.
pub(crate) struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

impl Worker {
    /// Starts the thread; `wake` asks the GUI for a frame after each result.
    pub(crate) fn spawn(
        loader: Box<dyn Loader>,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, inbox) = channel();
        let (outbox, done) = channel();
        std::thread::Builder::new()
            .name("dictation".into())
            .spawn(move || run(&inbox, &outbox, loader.as_ref(), &wake))?;
        Ok(Self { jobs, done })
    }

    /// False when the thread is gone.
    pub(crate) fn send(&self, job: Job) -> bool {
        self.jobs.send(job).is_ok()
    }

    pub(crate) fn try_recv(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }
}

struct Loaded {
    path: PathBuf,
    model: Box<dyn Transcriber>,
}

/// The loader and the model it loaded, on the worker thread only.
struct Engine<'a> {
    loader: &'a dyn Loader,
    loaded: Option<Loaded>,
}

fn run(inbox: &Receiver<Job>, outbox: &Sender<Done>, loader: &dyn Loader, wake: &dyn Fn()) {
    let mut engine = Engine {
        loader,
        loaded: None,
    };
    loop {
        let job = match inbox.recv_timeout(IDLE_UNLOAD) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                engine.loaded = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let done = match job {
            Job::Probe { chosen } => Done::Probed {
                model: model::current(chosen.as_deref()),
            },
            Job::Transcribe {
                id,
                recording,
                chosen,
                language,
            } => match engine.transcribe(&recording, chosen.as_deref(), &language) {
                Ok(text) => Done::Text { id, text },
                Err(error) => Done::Failed { id, error },
            },
        };
        if outbox.send(done).is_err() {
            return;
        }
        wake();
    }
}

impl Engine<'_> {
    fn transcribe(
        &mut self,
        recording: &Recording,
        chosen: Option<&Path>,
        language: &str,
    ) -> Result<String, String> {
        let speech = speech(recording)?;
        let path = model::current(chosen).ok_or_else(|| "Model not found.".to_owned())?;
        if self.loaded.as_ref().is_none_or(|l| l.path != path) {
            self.loaded = None;
            self.loaded = Some(Loaded {
                model: self.loader.load(&path)?,
                path,
            });
        }
        let Some(loaded) = self.loaded.as_mut() else {
            return Err("Model not loaded.".into());
        };
        let text = sanitize(&loaded.model.transcribe(&speech, language)?);
        if text.is_empty() {
            return Err("No words heard.".into());
        }
        Ok(text)
    }
}

/// The voiced part of `recording` at 16 kHz.
fn speech(recording: &Recording) -> Result<Vec<f32>, String> {
    if !recording.samples.is_empty() && recording.samples.iter().all(|s| *s == 0.0) {
        return Err(
            "The microphone gave only silence. Allow Terminator in System Settings → Privacy & Security → Microphone."
                .into(),
        );
    }
    let audio = to_whisper_rate(&recording.samples, recording.rate)?;
    let speech = gate(&audio, WHISPER_RATE);
    if speech.is_empty() {
        return Err("No speech heard.".into());
    }
    Ok(speech.to_vec())
}

/// The loader of builds without the `dictation` feature.
#[cfg(not(feature = "dictation"))]
pub(crate) struct NoEngine;

#[cfg(not(feature = "dictation"))]
impl Loader for NoEngine {
    fn load(&self, _: &Path) -> Result<Box<dyn Transcriber>, String> {
        Err("This build has no dictation engine.".into())
    }
}
