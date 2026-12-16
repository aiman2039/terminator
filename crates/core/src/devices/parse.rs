//! Parsers for `adb devices -l`, `xcrun simctl list devices booted -j` and
//! the PNG header.
use super::{Device, DeviceError, Platform, valid_id};

/// Rows of `adb devices -l`. Daemon start lines (`* daemon …`) and rows
/// with an unsafe serial are skipped.
#[must_use]
pub fn parse_adb_devices(text: &str) -> Vec<Device> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('*'))
        .filter(|line| !line.starts_with("List of devices"))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let id = words.next()?;
            let state = words.next()?;
            if !valid_id(id) {
                return None;
            }
            let mut model = None;
            for word in words {
                if let Some(value) = word.strip_prefix("model:") {
                    model = Some(value.replace('_', " "));
                }
            }
            Some(Device {
                platform: Platform::Android,
                id: id.to_owned(),
                name: model.unwrap_or_else(|| id.to_owned()),
                state: state.to_owned(),
            })
        })
        .collect()
}

/// `com.apple.CoreSimulator.SimRuntime.iOS-17-0` → `iOS 17.0`.
fn runtime_label(key: &str) -> String {
    let tail = key.rsplit('.').next().unwrap_or(key);
    match tail.split_once('-') {
        Some((os, version)) => format!("{os} {}", version.replace('-', ".")),
        None => tail.to_owned(),
    }
}

/// Booted simulators of `xcrun simctl list devices booted -j`.
pub fn parse_simctl(json: &[u8]) -> Result<Vec<Device>, DeviceError> {
    let value: serde_json::Value = serde_json::from_slice(json)
        .map_err(|e| DeviceError::Failed(format!("Unreadable simctl output: {e}")))?;
    let runtimes = value
        .get("devices")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| DeviceError::Failed("simctl output has no devices".into()))?;
    let mut devices = Vec::new();
    for (runtime, list) in runtimes {
        for entry in list.as_array().into_iter().flatten() {
            let text = |key: &str| entry.get(key).and_then(serde_json::Value::as_str);
            let (Some(id), Some(name), Some(state)) = (text("udid"), text("name"), text("state"))
            else {
                continue;
            };
            if state != "Booted" || !valid_id(id) {
                continue;
            }
            devices.push(Device {
                platform: Platform::Ios,
                id: id.to_owned(),
                name: format!("{name} ({})", runtime_label(runtime)),
                state: state.to_owned(),
            });
        }
    }
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(devices)
}

/// Width and height of a PNG, read from its header.
#[must_use]
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(SIGNATURE) || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let word = |range: std::ops::Range<usize>| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(range)?.try_into().ok()?))
    };
    Some((word(16..20)?, word(20..24)?))
}
