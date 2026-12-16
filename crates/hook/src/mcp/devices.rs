//! Device MCP tools: list running devices, take a screenshot, and tap,
//! type or press a key on an Android device. Every call is refused unless
//! the user turned on Settings → Agents → "Allow agents to control
//! devices". No tool boots, creates, erases, installs or launches anything.
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use terminator_core::devices::{self, Device, Input, Key, Tools};

/// Screenshots larger than this go to a file instead of an image block.
const INLINE_LIMIT: usize = 5 * 1024 * 1024;
/// Screenshot files kept in the runtime folder.
const KEEP_SHOTS: usize = 10;

pub(super) const NAMES: [&str; 5] = [
    "device_list",
    "device_screenshot",
    "device_tap",
    "device_type",
    "device_key",
];

const REFUSED: &str = "Agents may not control devices. The user can allow it in \
Terminator Settings → Agents → Allow agents to control devices.";

fn string(about: &str) -> Value {
    json!({"type": "string", "description": about})
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

/// The `tools/list` entries of the device tools.
pub(super) fn list() -> Vec<Value> {
    let device = string("Device ID from device_list (adb serial or simulator UDID)");
    let pixel = json!({"type": "integer", "minimum": 0});
    let entries = [
        (
            "device_list",
            "Running Android devices and booted iOS simulators. Never boots one.",
            schema(json!({}), &[]),
        ),
        (
            "device_screenshot",
            "A PNG screenshot of a running device.",
            schema(json!({"device": device}), &["device"]),
        ),
        (
            "device_tap",
            "Android only: tap at device pixels of the screenshot.",
            schema(
                json!({"device": device, "x": pixel, "y": pixel}),
                &["device", "x", "y"],
            ),
        ),
        (
            "device_type",
            "Android only: type printable ASCII text into the focused field.",
            schema(
                json!({"device": device, "text": string("Text, at most 500 characters")}),
                &["device", "text"],
            ),
        ),
        (
            "device_key",
            "Android only: press one key.",
            schema(
                json!({"device": device, "key": {"type": "string", "enum": Key::NAMES}}),
                &["device", "key"],
            ),
        ),
    ];
    entries
        .into_iter()
        .map(|(name, about, input)| json!({"name": name, "description": about, "inputSchema": input}))
        .collect()
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> Result<&'a str> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .with_context(|| format!("`{name}` must be a string"))
}

fn pixel(arguments: &Map<String, Value>, name: &str) -> Result<u32> {
    let value = arguments
        .get(name)
        .and_then(Value::as_u64)
        .with_context(|| format!("`{name}` must be a non-negative integer"))?;
    Ok(u32::try_from(value)?)
}

/// The tool's input, checked before any device command runs.
fn input(name: &str, arguments: &Map<String, Value>) -> Result<Option<Input>> {
    let allowed: &[&str] = match name {
        "device_list" => &[],
        "device_screenshot" => &["device"],
        "device_tap" => &["device", "x", "y"],
        "device_type" => &["device", "text"],
        _ => &["device", "key"],
    };
    if let Some(unknown) = arguments
        .keys()
        .find(|key| !allowed.contains(&key.as_str()))
    {
        bail!("Unknown argument `{unknown}`");
    }
    Ok(match name {
        "device_tap" => Some(Input::Tap(pixel(arguments, "x")?, pixel(arguments, "y")?)),
        "device_type" => {
            let typed = text(arguments, "text")?;
            devices::escape_text(typed)?;
            Some(Input::Text(typed.to_owned()))
        }
        "device_key" => {
            let key = text(arguments, "key")?;
            Some(Input::Key(Key::parse(key).with_context(|| {
                format!("`key` must be one of {}", Key::NAMES.join(", "))
            })?))
        }
        _ => None,
    })
}

fn find(tools: &Tools, id: &str) -> Result<Device> {
    ensure!(devices::valid_id(id), "Unsafe device ID");
    let listing = devices::list_blocking(tools);
    let device = listing
        .devices
        .into_iter()
        .find(|device| device.id == id)
        .with_context(|| format!("No running device `{id}`; see device_list"))?;
    ensure!(device.ready(), "{} is {}", device.name, device.state);
    Ok(device)
}

/// Runs a device tool. `None` when `name` is not a device tool.
pub(super) fn call(
    paths: impl FnOnce() -> Result<terminator_core::Paths>,
    name: &str,
    arguments: &Map<String, Value>,
) -> Option<Result<Value>> {
    NAMES.contains(&name).then(|| run(paths, name, arguments))
}

fn run(
    paths: impl FnOnce() -> Result<terminator_core::Paths>,
    name: &str,
    arguments: &Map<String, Value>,
) -> Result<Value> {
    let paths = paths()?;
    ensure!(devices::agents_allowed(&paths.data), REFUSED);
    let input = input(name, arguments)?;
    let tools = Tools::locate();
    if name == "device_list" {
        let listing = devices::list_blocking(&tools);
        let value = serde_json::to_value(&listing)?;
        return Ok(super::tool_result(
            serde_json::to_string_pretty(&value)?,
            Some(value),
            false,
        ));
    }
    let device = find(&tools, text(arguments, "device")?)?;
    let _ = devices::mark_agent_use(&paths.runtime, &device.id, name);
    match input {
        Some(input) => {
            devices::input_blocking(&tools, &device, &input)?;
            Ok(super::tool_result(
                format!("Sent to {}", device.name),
                None,
                false,
            ))
        }
        None => screenshot(&tools, &device, paths.runtime),
    }
}

fn screenshot(tools: &Tools, device: &Device, runtime: PathBuf) -> Result<Value> {
    let png = devices::screenshot_blocking(tools, device, &runtime)?;
    let (width, height) = devices::png_size(&png).unwrap_or_default();
    let about = format!("{} screenshot, {width}x{height} device pixels", device.name);
    if png.len() > INLINE_LIMIT {
        let file = devices::save_screenshot(&runtime, &device.id, &png, KEEP_SHOTS)?;
        let text = format!("{about}, saved to {}", file.display());
        return Ok(super::tool_result(text, None, false));
    }
    let data = base64::engine::general_purpose::STANDARD.encode(&png);
    Ok(json!({
        "content": [
            {"type": "text", "text": about},
            {"type": "image", "data": data, "mimeType": "image/png"},
        ],
        "isError": false,
    }))
}
