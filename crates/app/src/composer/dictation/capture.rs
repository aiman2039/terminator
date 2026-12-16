//! Microphone capture. The cpal input stream mixes to mono into a bounded
//! buffer in memory; nothing is written to disk. A trait stands in for the
//! hardware so tests need no microphone.
use super::MAX_RECORDING;
use super::signal::downmix;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::{Arc, Mutex, PoisonError};

/// Mono samples at `rate`, in memory only.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Recording {
    pub(crate) samples: Vec<f32>,
    pub(crate) rate: u32,
}

/// An open microphone stream. Dropping it closes the microphone.
pub(crate) trait Capture {
    /// Closes the stream and returns what it heard.
    fn finish(self: Box<Self>) -> Recording;
}

/// Opens a capture. Called only from an explicit click or the bound
/// push-to-talk key.
pub(crate) trait Microphone {
    fn open(&self) -> Result<Box<dyn Capture>, String>;
}

/// Mono samples with a fixed cap: past the cap, new audio is dropped.
#[derive(Debug)]
pub(crate) struct Buffer {
    samples: Vec<f32>,
    cap: usize,
}

impl Buffer {
    pub(crate) fn new(rate: u32) -> Self {
        let cap = usize::try_from(u64::from(rate).saturating_mul(MAX_RECORDING.as_secs()))
            .unwrap_or(usize::MAX);
        Self {
            samples: Vec::with_capacity(cap),
            cap,
        }
    }

    pub(crate) fn push(&mut self, mono: impl Iterator<Item = f32>) {
        let room = self.cap.saturating_sub(self.samples.len());
        self.samples.extend(mono.take(room));
    }

    pub(crate) fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

/// The default input device through cpal.
pub(crate) struct SystemMicrophone;

struct CpalCapture {
    stream: cpal::Stream,
    buffer: Arc<Mutex<Buffer>>,
    rate: u32,
}

impl Capture for CpalCapture {
    fn finish(self: Box<Self>) -> Recording {
        let _ = self.stream.pause();
        drop(self.stream);
        let samples = self
            .buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        Recording {
            samples,
            rate: self.rate,
        }
    }
}

impl Microphone for SystemMicrophone {
    fn open(&self) -> Result<Box<dyn Capture>, String> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| "No microphone found.".to_owned())?;
        let supported = device.default_input_config().map_err(denied)?;
        let config = supported.config();
        let rate = config.sample_rate;
        let buffer = Arc::new(Mutex::new(Buffer::new(rate)));
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config, &buffer),
            cpal::SampleFormat::I16 => build::<i16>(&device, &config, &buffer),
            cpal::SampleFormat::U16 => build::<u16>(&device, &config, &buffer),
            cpal::SampleFormat::I32 => build::<i32>(&device, &config, &buffer),
            other => return Err(format!("Unsupported microphone format {other}.")),
        }
        .map_err(denied)?;
        stream.play().map_err(denied)?;
        Ok(Box::new(CpalCapture {
            stream,
            buffer,
            rate,
        }))
    }
}

/// The text shown when the microphone does not open: on macOS that is
/// most often a denied privacy permission.
fn denied(error: impl std::fmt::Display) -> String {
    format!(
        "The microphone did not open ({error}). Allow Terminator in System Settings → Privacy & Security → Microphone."
    )
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buffer: &Arc<Mutex<Buffer>>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let buffer = Arc::clone(buffer);
    let channels = config.channels;
    let mut mono = Vec::new();
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            mono.clear();
            mono.extend(data.iter().map(|&sample| sample.to_sample::<f32>()));
            if let Ok(mut buffer) = buffer.lock() {
                buffer.push(downmix(&mono, channels));
            }
        },
        |_| {},
        None,
    )
}
