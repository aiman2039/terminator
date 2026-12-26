use super::capture::{Buffer, Capture, Microphone, Recording};
use super::signal::{WHISPER_RATE, downmix, gate, insert_at, sanitize, to_whisper_rate};
use super::worker::{Loader, Transcriber};
use super::*;
use crate::composer::Composer;
use crate::{Action, App, shortcuts};
use eframe::egui;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type Counter = Arc<AtomicUsize>;

fn count(counter: &Counter) -> usize {
    counter.load(Ordering::SeqCst)
}

/// `count` samples of a 440 Hz tone at `rate`.
fn tone(rate: u16, count: usize, amplitude: f32) -> Vec<f32> {
    let step = 440.0 * std::f32::consts::TAU / f32::from(rate);
    std::iter::successors(Some(0.0_f32), |phase| Some(phase + step))
        .take(count)
        .map(|phase| amplitude * phase.sin())
        .collect()
}

/// A microphone that "hears" a fixed recording; counts its opens.
struct FakeMicrophone {
    heard: Recording,
    opens: Counter,
}

struct FakeCapture(Recording);

impl Capture for FakeCapture {
    fn finish(self: Box<Self>) -> Recording {
        self.0
    }
}

impl Microphone for FakeMicrophone {
    fn open(&self) -> Result<Box<dyn Capture>, String> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeCapture(self.heard.clone())))
    }
}

/// A model that answers with fixed text (control bytes included), and
/// counts loads.
struct FakeLoader {
    answer: String,
    loads: Counter,
}

struct FakeModel(String);

impl Transcriber for FakeModel {
    fn transcribe(&mut self, audio: &[f32], language: &str) -> Result<String, String> {
        assert_ne!(audio.len(), 0);
        assert_eq!(language, "en");
        Ok(self.0.clone())
    }
}

impl Loader for FakeLoader {
    fn load(&self, _: &Path) -> Result<Box<dyn Transcriber>, String> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeModel(self.answer.clone())))
    }
}

struct Fakes {
    opens: Counter,
    loads: Counter,
}

fn fake_dictation(answer: &str) -> (Dictation, Fakes) {
    let fakes = Fakes {
        opens: Arc::default(),
        loads: Arc::default(),
    };
    let mut heard = vec![0.001; 24_000];
    heard.extend(tone(48_000, 48_000, 0.3));
    let microphone = FakeMicrophone {
        heard: Recording {
            samples: heard,
            rate: 48_000,
        },
        opens: Arc::clone(&fakes.opens),
    };
    let loader = FakeLoader {
        answer: answer.into(),
        loads: Arc::clone(&fakes.loads),
    };
    (
        Dictation::new(Box::new(microphone), Box::new(loader)),
        fakes,
    )
}

/// A model file the worker can find.
fn model_file(dir: &Path) -> std::path::PathBuf {
    let path = dir.join(model::MODEL_FILE);
    std::fs::write(&path, b"fake").unwrap();
    path
}

/// Polls `dictation` until the worker answers; at most 5 s.
fn wait_for_text(dictation: &mut Dictation) -> Option<String> {
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if let Some(text) = dictation.poll() {
            return Some(text);
        }
        if !dictation.busy() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

#[test]
fn resampling_48_khz_to_16_khz_keeps_the_duration() {
    let one_second = tone(48_000, 48_000, 0.5);
    let out = to_whisper_rate(&one_second, 48_000).unwrap();
    assert_eq!(WHISPER_RATE, 16_000);
    assert!(out.len().abs_diff(16_000) <= 160, "{}", out.len());
    let same = to_whisper_rate(&one_second[..1000], WHISPER_RATE).unwrap();
    assert_eq!(same.len(), 1000);
    let cd = to_whisper_rate(&tone(44_100, 22_050, 0.5), 44_100).unwrap();
    assert!(cd.len().abs_diff(8_000) <= 80, "{}", cd.len());
}

#[test]
fn downmix_averages_the_channels() {
    let stereo = [1.0, 0.0, 0.5, 0.5];
    assert_eq!(downmix(&stereo, 2).collect::<Vec<_>>(), vec![0.5, 0.5]);
}

#[test]
fn energy_gate_trims_silence_and_drops_silence_only() {
    let mut audio = vec![0.0; 16_000];
    audio.extend(tone(16_000, 8_000, 0.2));
    audio.extend(vec![0.0; 16_000]);
    let speech = gate(&audio, 16_000);
    // Half a second of tone (8000) plus at most 200 ms (3200) of pad on
    // each side and one 20 ms frame (320).
    assert!(speech.len() >= 8_000, "{}", speech.len());
    assert!(speech.len() <= 14_720, "{}", speech.len());
    assert_eq!(gate(&[0.001; 16_000], 16_000).len(), 0);
    assert_eq!(gate(&[], 16_000).len(), 0);
}

#[test]
fn insert_at_a_multibyte_caret_keeps_utf8_and_adds_spaces() {
    let text = "héllo wörld";
    // Byte 2 is inside "é": the insert moves back to its start.
    let (out, caret) = insert_at(text, 2, "ab");
    assert_eq!(out, "h ab éllo wörld");
    assert_eq!(out.get(..caret), Some("h ab"));
    let after_space = "héllo ".len();
    let (out, caret) = insert_at(text, after_space, "big");
    assert_eq!(out, "héllo big wörld");
    assert_eq!(out.get(..caret), Some("héllo big"));
    let (out, caret) = insert_at("", 0, "hi");
    assert_eq!((out.as_str(), caret), ("hi", 2));
    let (out, _) = insert_at("日本", 100, "語");
    assert_eq!(out, "日本 語");
}

#[test]
fn sanitiser_strips_line_breaks_escape_and_markers() {
    assert_eq!(
        sanitize(" Hello\r\nworld\n\x1bX red\x07 [BLANK_AUDIO] done\u{9b} [ok"),
        "Hello world X red done [ok"
    );
    assert_eq!(sanitize("[BLANK_AUDIO]"), "");
    let clean = sanitize("a\nb\rc\td\x1b");
    assert!(!clean.contains(['\n', '\r', '\t', '\x1b']));
}

#[test]
fn buffer_stops_at_the_two_minute_cap() {
    let mut buffer = Buffer::new(10);
    buffer.push(std::iter::repeat_n(0.5, 5_000));
    assert_eq!(MAX_RECORDING.as_secs(), 120);
    assert_eq!(buffer.take().len(), 1_200);
}

#[test]
fn mock_capture_transcribes_once_and_loads_the_model_lazily() {
    let dir = tempfile::tempdir().unwrap();
    let path = model_file(dir.path());
    let ctx = egui::Context::default();
    let (mut dictation, fakes) = fake_dictation("hello\nthere\x1b");
    assert_eq!(count(&fakes.loads), 0, "no load before a job");
    dictation.start("s", false);
    assert!(dictation.recording());
    assert_eq!(count(&fakes.opens), 1);
    // A second start while recording opens nothing.
    dictation.start("s", false);
    assert_eq!(count(&fakes.opens), 1);
    dictation.stop(&ctx, Some(path.clone()), "en");
    assert_eq!(
        wait_for_text(&mut dictation).as_deref(),
        Some("hello there")
    );
    assert!(!dictation.busy());
    dictation.start("s", false);
    dictation.stop(&ctx, Some(path), "en");
    assert!(wait_for_text(&mut dictation).is_some());
    assert_eq!(count(&fakes.loads), 1, "the model stays loaded");
}

#[test]
fn a_missing_model_reports_model_not_found() {
    let ctx = egui::Context::default();
    let (mut dictation, fakes) = fake_dictation("words");
    dictation.start("s", false);
    let gone = std::path::PathBuf::from("/nonexistent/terminator/model.bin");
    dictation.stop(&ctx, Some(gone), "en");
    assert_eq!(wait_for_text(&mut dictation), None);
    assert_eq!(dictation.note.as_deref(), Some("Model not found."));
    assert_eq!(count(&fakes.loads), 0);
}

#[test]
fn cancel_drops_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = model_file(dir.path());
    let ctx = egui::Context::default();
    let (mut dictation, _fakes) = fake_dictation("words");
    dictation.start("s", false);
    dictation.stop(&ctx, Some(path), "en");
    dictation.cancel();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(dictation.poll(), None);
}

#[test]
fn bundled_model_is_found_in_the_app_bundle_or_beside_the_binary() {
    let exe = Path::new("/Applications/Terminator.app/Contents/MacOS/terminator");
    let candidates = model::bundled_candidates(exe);
    assert!(
        candidates.contains(
            &Path::new(
                "/Applications/Terminator.app/Contents/Resources/models/ggml-base.en-q5_1.bin"
            )
            .to_path_buf()
        )
    );
    assert!(
        candidates.contains(
            &Path::new("/Applications/Terminator.app/Contents/MacOS/models/ggml-base.en-q5_1.bin")
                .to_path_buf()
        )
    );
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        model::resolve(None, Some(&dir.path().join("terminator"))),
        None
    );
    std::fs::create_dir(dir.path().join("models")).unwrap();
    let path = model_file(&dir.path().join("models"));
    assert_eq!(
        model::resolve(None, Some(&dir.path().join("terminator"))),
        Some(path.clone())
    );
    // A chosen file that is gone does not fall back to the bundled one.
    let gone = dir.path().join("gone.bin");
    assert_eq!(
        model::resolve(Some(&gone), Some(&dir.path().join("terminator"))),
        None
    );
}

#[test]
fn dictate_is_unbound_by_default() {
    let defaults = terminator_core::Settings::default().keybindings;
    assert_eq!(shortcuts::binding(&defaults, Action::Dictate.id()).len(), 0);
}

/// A real PTY running `cat`: it echoes whatever is written to it.
#[cfg(unix)]
fn echo_backend(app: &mut App, ctx: &egui::Context, sid: &str) {
    let backend = egui_term::TerminalBackend::new(
        7,
        ctx.clone(),
        app.pty_tx.clone(),
        egui_term::BackendSettings {
            shell: "/bin/cat".into(),
            ..Default::default()
        },
    )
    .unwrap();
    app.backends.insert(sid.to_owned(), backend);
}

#[cfg(unix)]
fn screen(app: &mut App, sid: &str) -> String {
    let backend = app.backends.get_mut(sid).unwrap();
    backend.sync();
    backend.select_all();
    backend.selectable_content()
}

/// One frame with `events`; returns the key presses left for the panes.
fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) -> usize {
    let mut left = 0;
    let raw = egui::RawInput {
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        app.dispatch_shortcuts(ui.ctx(), false);
        app.poll_dictation(ui.ctx());
        left = ui.input(|i| {
            i.events
                .iter()
                .filter(|e| matches!(e, egui::Event::Key { .. }))
                .count()
        });
    });
    output.textures_delta.clear();
    left
}

#[cfg(unix)]
fn key(chord: &str, pressed: bool) -> Vec<egui::Event> {
    let chord = shortcuts::parse(chord).unwrap();
    vec![
        egui::Event::ModifiersChanged(chord.modifiers),
        egui::Event::Key {
            key: chord.key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: chord.modifiers,
        },
    ]
}

#[test]
#[cfg(unix)]
fn dictation_never_writes_to_pty() {
    let (mut app, ctx, dir) = crate::app::fixture();
    let path = model_file(dir.path());
    app.preferences.dictation.model = Some(path);
    echo_backend(&mut app, &ctx, "s1");
    let (dictation, fakes) = fake_dictation("dictated words\r\n");
    app.composer.dictation = dictation;
    app.composer.open = Some(Composer {
        target: "s1".into(),
        text: "Fix ".into(),
        caret: 4,
        ..Composer::default()
    });
    let chord = "ctrl+alt+D";
    app.state
        .settings
        .keybindings
        .insert(Action::Dictate.id().into(), chord.into());
    // Press: the chord is consumed (no key left for a terminal) and the
    // microphone opens; release stops and transcribes.
    assert_eq!(frame(&mut app, &ctx, key(chord, true)), 0);
    assert!(app.composer.dictation.recording());
    assert_eq!(count(&fakes.opens), 1);
    frame(&mut app, &ctx, key(chord, false));
    let started = std::time::Instant::now();
    while app.composer.dictation.busy() && started.elapsed() < Duration::from_secs(5) {
        frame(&mut app, &ctx, Vec::new());
        std::thread::sleep(Duration::from_millis(10));
    }
    let open = app.composer.open.as_ref().unwrap();
    assert_eq!(open.text, "Fix dictated words");
    // Only the draft changed: no paste, no history, no Enter, no queue.
    assert_eq!(app.preferences.prompt_history.len(), 0);
    assert_eq!(app.composer.queues.len(), 0);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!screen(&mut app, "s1").contains("dictated"));
    // With the composer closed, the chord is still consumed and records
    // nothing.
    app.composer.open = None;
    assert_eq!(frame(&mut app, &ctx, key(chord, true)), 0);
    assert!(!app.composer.dictation.busy());
    assert_eq!(count(&fakes.opens), 1);
    frame(&mut app, &ctx, key(chord, false));
    assert!(!screen(&mut app, "s1").contains("dictated"));
}

#[test]
fn closing_the_composer_closes_the_microphone() {
    let (mut app, ctx, _dir) = crate::app::fixture();
    let (dictation, _fakes) = fake_dictation("words");
    app.composer.dictation = dictation;
    app.composer.open = Some(Composer {
        target: "s1".into(),
        ..Composer::default()
    });
    app.toggle_dictation(&ctx, "s1", false);
    assert!(app.composer.dictation.recording());
    app.composer.open = None;
    frame(&mut app, &ctx, Vec::new());
    assert!(!app.composer.dictation.busy());
}

/// End to end with the real model and a WAV file: needs the `dictation`
/// feature, `TERMINATOR_DICTATION_MODEL` and `TERMINATOR_DICTATION_WAV`
/// (16-bit mono PCM). Run with `--ignored`.
#[test]
#[ignore = "needs the speech model and a WAV file"]
#[cfg(feature = "dictation")]
fn whisper_transcribes_a_wav_file() {
    let model = std::env::var_os("TERMINATOR_DICTATION_MODEL").map(std::path::PathBuf::from);
    let wav = std::env::var_os("TERMINATOR_DICTATION_WAV").map(std::path::PathBuf::from);
    let (Some(model), Some(wav)) = (model, wav) else {
        panic!("Set TERMINATOR_DICTATION_MODEL and TERMINATOR_DICTATION_WAV.");
    };
    let bytes = std::fs::read(wav).unwrap();
    let rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
    let data = bytes
        .windows(4)
        .position(|w| w == b"data")
        .unwrap()
        .saturating_add(8);
    let samples: Vec<f32> = bytes[data..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| f32::from(i16::from_le_bytes(b)) / 32768.0)
        .collect();
    let audio = to_whisper_rate(&samples, rate).unwrap();
    let mut engine = whisper::WhisperLoader.load(&model).unwrap();
    let text = sanitize(&engine.transcribe(&audio, "en").unwrap());
    assert!(!text.is_empty(), "no text from {}", model.display());
}
