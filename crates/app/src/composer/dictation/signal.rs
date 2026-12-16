//! Audio and text steps of dictation that need no hardware: resampling to
//! 16 kHz mono, the energy gate, the text sanitiser and the caret insert.
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

/// The sample rate whisper.cpp takes.
pub(crate) const WHISPER_RATE: u32 = 16_000;
/// Gate frame length.
const GATE_FRAME_MS: u32 = 20;
/// RMS level of a frame with speech (about -40 dBFS).
pub(crate) const GATE_RMS: f32 = 0.01;
/// Audio kept before the first and after the last voiced frame.
const GATE_PAD_MS: u32 = 200;

/// Mixes interleaved `channels` down to mono.
pub(crate) fn downmix(data: &[f32], channels: u16) -> impl Iterator<Item = f32> + '_ {
    let channels = channels.max(1);
    let scale = 1.0 / f32::from(channels);
    data.chunks(usize::from(channels))
        .map(move |frame| frame.iter().sum::<f32>() * scale)
}

/// `mono` at `rate` resampled to [`WHISPER_RATE`].
pub(crate) fn to_whisper_rate(mono: &[f32], rate: u32) -> Result<Vec<f32>, String> {
    if rate == WHISPER_RATE || mono.is_empty() {
        return Ok(mono.to_vec());
    }
    let mut resampler = Fft::<f32>::new(
        rate as usize,
        WHISPER_RATE as usize,
        1024,
        1,
        FixedSync::Input,
    )
    .map_err(|error| format!("Resampler: {error}"))?;
    let input = InterleavedSlice::new(mono, 1, mono.len()).map_err(|error| error.to_string())?;
    let output = resampler
        .process_all(&input, mono.len(), None)
        .map_err(|error| format!("Resample: {error}"))?;
    Ok(output.take_data())
}

/// The part of `samples` from the first to the last frame whose RMS
/// reaches [`GATE_RMS`], with a short pad. Empty when no frame does.
#[must_use]
pub(crate) fn gate(samples: &[f32], rate: u32) -> &[f32] {
    let frame = millis(rate, GATE_FRAME_MS).max(1);
    let voiced = |chunk: &[f32]| {
        let (sum, count) = chunk.iter().fold((0.0_f32, 0.0_f32), |(sum, count), s| {
            (sum + s * s, count + 1.0)
        });
        (sum / count.max(1.0)).sqrt() >= GATE_RMS
    };
    let mut chunks = samples.chunks(frame).enumerate().filter(|(_, c)| voiced(c));
    let Some((first, _)) = chunks.next() else {
        return &[];
    };
    let last = chunks.next_back().map_or(first, |(index, _)| index);
    let pad = millis(rate, GATE_PAD_MS);
    let start = first.saturating_mul(frame).saturating_sub(pad);
    let end = last
        .saturating_add(1)
        .saturating_mul(frame)
        .saturating_add(pad)
        .min(samples.len());
    samples.get(start..end).unwrap_or_default()
}

/// Samples in `ms` milliseconds at `rate`.
fn millis(rate: u32, ms: u32) -> usize {
    (u64::from(rate).saturating_mul(u64::from(ms)) / 1000)
        .try_into()
        .unwrap_or(usize::MAX)
}

/// Dictated text safe for the draft: line breaks and tabs become spaces,
/// other control characters (ESC, C1) go, whisper's `[BLANK_AUDIO]`-style
/// markers go, and runs of spaces become one.
#[must_use]
pub(crate) fn sanitize(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // A closed `[...]` is a marker; a lone `[` stays.
        if c == '['
            && let Some(end) = rest.find(']')
        {
            rest = rest.get(end.saturating_add(1)..).unwrap_or_default();
            continue;
        }
        if c.is_whitespace() {
            plain.push(' ');
        } else if !c.is_control() {
            plain.push(c);
        }
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` with `words` put at byte offset `caret` (moved back to a char
/// boundary), with one space on each side where a word touches it.
/// Returns the new text and the caret after the insert.
#[must_use]
pub(crate) fn insert_at(text: &str, caret: usize, words: &str) -> (String, usize) {
    let at = text.floor_char_boundary(caret.min(text.len()));
    let (head, tail) = text.split_at(at);
    let before = head.chars().next_back().is_some_and(|c| !c.is_whitespace());
    let after = tail.chars().next().is_some_and(|c| !c.is_whitespace());
    let mut out = String::with_capacity(text.len().saturating_add(words.len()).saturating_add(2));
    out.push_str(head);
    if before && !words.is_empty() {
        out.push(' ');
    }
    out.push_str(words);
    let caret = out.len();
    if after && !words.is_empty() {
        out.push(' ');
    }
    out.push_str(tail);
    (out, caret)
}
