//! Mobile devices that already run: Android devices and emulators through
//! `adb`, booted iOS simulators through `xcrun simctl` (macOS only).
//!
//! Only lists, screenshots and explicit input. Nothing here boots, creates,
//! erases or installs anything, and `adb kill-server` is never run. A tool
//! that is not installed gives a hint, not an error.
mod commands;
mod parse;
#[cfg(test)]
mod tests;

pub use commands::{
    Call, Tools, input_blocking, input_call, list_blocking, list_calls, list_failure_hint,
    parse_list, screenshot_blocking, screenshot_bytes, screenshot_call,
};
pub use parse::{parse_adb_devices, parse_simctl, png_size};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Most characters one text input sends.
pub const MAX_TEXT: usize = 500;
/// Largest screenshot read from a tool.
pub const SCREENSHOT_LIMIT: usize = 32 * 1024 * 1024;
/// Time limit of a device list.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// Time limit of a screenshot.
pub const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(5);
/// Time limit of one input (tap, text, key, URL).
pub const INPUT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the GUI shows "agent controlled" after an agent's device call.
pub const AGENT_CHIP_SECS: u64 = 60;
/// Key in `ui-preferences.json`: agents may use the device MCP tools.
pub const CONSENT_KEY: &str = "agent_device_control";

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("{0}")]
    Refused(String),
    #[error("{0} is not installed")]
    MissingTool(&'static str),
    #[error("{0}")]
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Android,
    Ios,
}

impl Platform {
    /// The name people know: `Android` or `iOS`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Android => "Android",
            Self::Ios => "iOS",
        }
    }
}

/// One running device or simulator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub platform: Platform,
    /// `adb` serial or simulator UDID.
    pub id: String,
    pub name: String,
    /// `device`, `offline`, `unauthorized` (adb) or `Booted` (simctl).
    pub state: String,
}

impl Device {
    /// The device takes screenshots and input.
    #[must_use]
    pub fn ready(&self) -> bool {
        matches!(self.state.as_str(), "device" | "Booted")
    }
}

/// The running devices, and hints for tools that are missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub devices: Vec<Device>,
    pub hints: Vec<String>,
}

/// Android keys the panel and the agent tools may press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Back,
    Home,
    AppSwitch,
    Enter,
    Delete,
}

impl Key {
    pub const NAMES: [&str; 5] = ["back", "home", "app_switch", "enter", "delete"];

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "back" => Self::Back,
            "home" => Self::Home,
            "app_switch" => Self::AppSwitch,
            "enter" => Self::Enter,
            "delete" => Self::Delete,
            _ => return None,
        })
    }

    /// The Android key code for `input keyevent`.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::Back => 4,
            Self::Home => 3,
            Self::AppSwitch => 187,
            Self::Enter => 66,
            Self::Delete => 67,
        }
    }
}

/// One explicit input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Android: a tap at device pixels.
    Tap(u32, u32),
    /// Android: text typed into the focused field.
    Text(String),
    /// Android: one key.
    Key(Key),
    /// iOS simulator: open a URL.
    OpenUrl(String),
}

/// True for an `adb` serial or a simulator UDID that is safe as one argument.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

/// `text` as one argument of `adb shell input text`: printable ASCII only,
/// at most [`MAX_TEXT`] characters, spaces as `%s`, single-quoted for the
/// device shell.
pub fn escape_text(text: &str) -> Result<String, DeviceError> {
    if text.is_empty() {
        return Err(DeviceError::Refused("Type some text first".into()));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(DeviceError::Refused(format!(
            "Text is longer than {MAX_TEXT} characters"
        )));
    }
    if !text.chars().all(|c| matches!(c, ' '..='~')) {
        return Err(DeviceError::Refused(
            "Only printable ASCII text can be typed (no line breaks or control characters)".into(),
        ));
    }
    if text.contains("%s") {
        return Err(DeviceError::Refused(
            "`%s` cannot be typed: Android reads it as a space".into(),
        ));
    }
    let spaced = text.replace(' ', "%s");
    Ok(format!("'{}'", spaced.replace('\'', r"'\''")))
}

/// Maps a click at `click` (points from the image's top-left corner) on an
/// image shown at `shown` points to device pixels of an `image`-sized
/// screenshot. `None` outside the image or for an empty size.
#[must_use]
pub fn map_point(click: (f32, f32), shown: (f32, f32), image: (u32, u32)) -> Option<(u32, u32)> {
    let (x, y) = click;
    let (width, height) = shown;
    let valid = |v: f32| v.is_finite() && v > 0.0;
    if !valid(width) || !valid(height) || image.0 == 0 || image.1 == 0 {
        return None;
    }
    if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
        return None;
    }
    let scale = |at: f32, size: f32, pixels: u32| {
        let max = pixels.saturating_sub(1);
        // In range by the checks above; the cast only drops the fraction.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative screen coordinate below 2^24"
        )]
        let pixel = (at / size * pixels as f32).floor() as u32;
        pixel.min(max)
    };
    Some((scale(x, width, image.0), scale(y, height, image.1)))
}

/// The user's answer to "Allow agents to control devices" (default off).
/// Blocking: call it off the GUI thread.
#[must_use]
pub fn agents_allowed(data: &Path) -> bool {
    std::fs::read(data.join(crate::ui_preferences::FILE))
        .ok()
        .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
        .and_then(|prefs| prefs.get(CONSENT_KEY)?.as_bool())
        .unwrap_or(false)
}

/// The last device call of an agent, for the GUI's "agent controlled" chip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentUse {
    pub device: String,
    pub tool: String,
    pub at: u64,
}

fn agent_use_file(runtime: &Path) -> PathBuf {
    runtime.join("devices").join("agent-use.json")
}

/// Records an agent's device call (0600 file in the runtime folder).
pub fn mark_agent_use(runtime: &Path, device: &str, tool: &str) -> Result<(), DeviceError> {
    let record = AgentUse {
        device: device.to_owned(),
        tool: tool.to_owned(),
        at: crate::now(),
    };
    let bytes = serde_json::to_vec(&record).map_err(|e| DeviceError::Failed(e.to_string()))?;
    crate::atomic_write(&agent_use_file(runtime), &bytes)
        .map_err(|e| DeviceError::Failed(e.to_string()))
}

/// The agent's device call of the last [`AGENT_CHIP_SECS`] seconds, if any.
#[must_use]
pub fn recent_agent_use(runtime: &Path, now: u64) -> Option<AgentUse> {
    let bytes = std::fs::read(agent_use_file(runtime)).ok()?;
    let record: AgentUse = serde_json::from_slice(&bytes).ok()?;
    (now.saturating_sub(record.at) <= AGENT_CHIP_SECS).then_some(record)
}

/// Saves a screenshot as a 0600 file under `runtime/devices/shots` and
/// keeps only the newest `keep` files there.
pub fn save_screenshot(
    runtime: &Path,
    device: &str,
    png: &[u8],
    keep: usize,
) -> Result<PathBuf, DeviceError> {
    let dir = runtime.join("devices").join("shots");
    let name = format!("{}-{}.png", device.replace(':', "_"), crate::id());
    let path = dir.join(name);
    crate::atomic_write(&path, png).map_err(|e| DeviceError::Failed(e.to_string()))?;
    let mut shots: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .map_err(|e| DeviceError::Failed(e.to_string()))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    shots.sort_by_key(|shot| std::cmp::Reverse(shot.0));
    for (_, old) in shots.iter().skip(keep) {
        if old != &path {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(path)
}
