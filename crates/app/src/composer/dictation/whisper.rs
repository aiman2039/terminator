//! The whisper.cpp engine (`dictation` feature). Runs only on the
//! dictation thread.
use super::worker::{Loader, Transcriber};
use std::path::Path;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub(crate) struct WhisperLoader;

struct Whisper {
    context: WhisperContext,
}

impl Loader for WhisperLoader {
    fn load(&self, path: &Path) -> Result<Box<dyn Transcriber>, String> {
        // Keeps whisper.cpp and GGML logs off the GUI's stderr.
        whisper_rs::install_logging_hooks();
        let context = WhisperContext::new_with_params(path, WhisperContextParameters::default())
            .map_err(|error| format!("The model did not load: {error}"))?;
        Ok(Box::new(Whisper { context }))
    }
}

impl Transcriber for Whisper {
    fn transcribe(&mut self, audio: &[f32], language: &str) -> Result<String, String> {
        let mut state = self
            .context
            .create_state()
            .map_err(|error| error.to_string())?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get().min(8))
            .try_into()
            .unwrap_or(4);
        params.set_n_threads(threads);
        params.set_language(Some(language));
        params.set_no_context(true);
        params.set_suppress_blank(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        state
            .full(params, audio)
            .map_err(|error| format!("Transcription failed: {error}"))?;
        let mut text = String::new();
        for segment in state.as_iter() {
            if let Ok(words) = segment.to_str_lossy() {
                text.push_str(&words);
                text.push(' ');
            }
        }
        Ok(text)
    }
}
