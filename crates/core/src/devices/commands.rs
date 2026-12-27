//! The `adb` and `xcrun simctl` command lines, built without a shell.
//! Every command has a short time limit. No command boots, creates,
//! erases or installs anything, and none stops the adb server.
use super::{
    Device, DeviceError, INPUT_TIMEOUT, Input, LIST_TIMEOUT, Listing, Platform, SCREENSHOT_LIMIT,
    SCREENSHOT_TIMEOUT, escape_text, parse, valid_id,
};
use crate::CommandOptions;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The installed device tools; `None` when a tool is missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    pub adb: Option<PathBuf>,
    /// `xcrun`, macOS only.
    pub xcrun: Option<PathBuf>,
}

impl Tools {
    /// `adb` on PATH or in the Android SDK folders; `xcrun` on macOS.
    /// Blocking (file checks): call it off the GUI thread.
    #[must_use]
    pub fn locate() -> Self {
        let adb = crate::find_executable("adb").or_else(|| {
            sdk_roots()
                .into_iter()
                .map(|root| root.join("platform-tools").join("adb"))
                .find(|path| crate::is_executable_file(path))
        });
        let xcrun = if cfg!(target_os = "macos") {
            crate::find_executable("xcrun")
        } else {
            None
        };
        Self { adb, xcrun }
    }

    /// Like [`Self::locate`], but only in `paths` (an explicit PATH).
    #[must_use]
    pub fn locate_in(paths: &[PathBuf]) -> Self {
        Self {
            adb: crate::find_executable_in("adb", paths),
            xcrun: if cfg!(target_os = "macos") {
                crate::find_executable_in("xcrun", paths)
            } else {
                None
            },
        }
    }
}

fn sdk_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    if let Some(base) = directories::BaseDirs::new() {
        roots.push(base.home_dir().join("Library/Android/sdk"));
        roots.push(base.home_dir().join("Android/Sdk"));
    }
    roots
}

/// One command line and its limits.
pub struct Call {
    pub command: Command,
    pub options: CommandOptions,
}

fn call(program: &Path, args: &[&str], timeout: std::time::Duration) -> Call {
    let mut command = crate::command(program);
    command.args(args);
    Call {
        command,
        options: CommandOptions {
            timeout,
            ..CommandOptions::default()
        },
    }
}

const ADB_HINT: &str =
    "Android: adb not found. Install the Android SDK platform-tools to list devices.";
const XCRUN_HINT: &str = "iOS: xcrun not found. Install Xcode to list booted simulators.";
/// `xcrun` of the Command Line Tools alone has no `simctl`.
const SIMCTL_HINT: &str = "iOS: simctl not found. Install Xcode (the Command Line Tools have no simulators) to list booted simulators.";

/// The hint for a list command of `platform` that failed with `error`.
#[must_use]
pub fn list_failure_hint(platform: Platform, error: &DeviceError) -> String {
    let text = error.to_string();
    if platform == Platform::Ios && text.contains("unable to find utility \"simctl\"") {
        return SIMCTL_HINT.to_owned();
    }
    format!("{}: {text}", platform.label())
}

/// The list commands of the installed tools, and hints for missing ones.
#[must_use]
pub fn list_calls(tools: &Tools) -> (Vec<(Platform, Call)>, Vec<String>) {
    let mut calls = Vec::new();
    let mut hints = Vec::new();
    match &tools.adb {
        Some(adb) => calls.push((
            Platform::Android,
            call(adb, &["devices", "-l"], LIST_TIMEOUT),
        )),
        None => hints.push(ADB_HINT.to_owned()),
    }
    match &tools.xcrun {
        Some(xcrun) => calls.push((
            Platform::Ios,
            call(
                xcrun,
                &["simctl", "list", "devices", "booted", "-j"],
                LIST_TIMEOUT,
            ),
        )),
        None if cfg!(target_os = "macos") => hints.push(XCRUN_HINT.to_owned()),
        None => {}
    }
    (calls, hints)
}

/// The devices of one list command's output.
pub fn parse_list(platform: Platform, output: &Output) -> Result<Vec<Device>, DeviceError> {
    match platform {
        Platform::Android => Ok(parse::parse_adb_devices(&String::from_utf8_lossy(
            &output.stdout,
        ))),
        Platform::Ios => parse::parse_simctl(&output.stdout),
    }
}

fn ready(device: &Device) -> Result<(), DeviceError> {
    if !valid_id(&device.id) {
        return Err(DeviceError::Refused("Unsafe device ID".into()));
    }
    if !device.ready() {
        return Err(DeviceError::Refused(format!(
            "{} is {}",
            device.name, device.state
        )));
    }
    Ok(())
}

/// The screenshot command, and the private file it writes (iOS) that
/// [`screenshot_bytes`] reads and removes. `runtime` is the 0700 runtime
/// folder.
pub fn screenshot_call(
    tools: &Tools,
    device: &Device,
    runtime: &Path,
) -> Result<(Call, Option<PathBuf>), DeviceError> {
    ready(device)?;
    let mut shot = match device.platform {
        Platform::Android => {
            let adb = tools
                .adb
                .as_deref()
                .ok_or(DeviceError::MissingTool("adb"))?;
            let args = ["-s", &device.id, "exec-out", "screencap", "-p"];
            (call(adb, &args, SCREENSHOT_TIMEOUT), None)
        }
        Platform::Ios => {
            let xcrun = tools
                .xcrun
                .as_deref()
                .ok_or(DeviceError::MissingTool("xcrun"))?;
            let dir = runtime.join("devices");
            std::fs::create_dir_all(&dir).map_err(|e| DeviceError::Failed(e.to_string()))?;
            let file = dir.join(format!("ios-{}.png", crate::id()));
            let path = file.to_string_lossy().into_owned();
            let args = [
                "simctl",
                "io",
                &device.id,
                "screenshot",
                "--type=png",
                &path,
            ];
            (call(xcrun, &args, SCREENSHOT_TIMEOUT), Some(file))
        }
    };
    shot.0.options.stdout_limit = SCREENSHOT_LIMIT;
    Ok(shot)
}

/// The PNG of a finished screenshot command. A file is read and removed.
pub fn screenshot_bytes(output: Output, file: Option<PathBuf>) -> Result<Vec<u8>, DeviceError> {
    let bytes = match file {
        Some(file) => {
            let read = std::fs::read(&file);
            let _ = std::fs::remove_file(&file);
            read.map_err(|e| DeviceError::Failed(format!("Screenshot file: {e}")))?
        }
        None => output.stdout,
    };
    if parse::png_size(&bytes).is_none() {
        return Err(DeviceError::Failed(
            "The device did not return a PNG screenshot".into(),
        ));
    }
    Ok(bytes)
}

/// The command of one explicit input.
pub fn input_call(tools: &Tools, device: &Device, input: &Input) -> Result<Call, DeviceError> {
    ready(device)?;
    let id = device.id.as_str();
    match (device.platform, input) {
        (Platform::Android, Input::OpenUrl(_)) => Err(DeviceError::Refused(
            "Open URL is for iOS simulators".into(),
        )),
        (Platform::Android, input) => {
            let adb = tools
                .adb
                .as_deref()
                .ok_or(DeviceError::MissingTool("adb"))?;
            let words: Vec<String> = match input {
                Input::Tap(x, y) => vec!["tap".into(), x.to_string(), y.to_string()],
                Input::Text(text) => vec!["text".into(), escape_text(text)?],
                Input::Key(key) => vec!["keyevent".into(), key.code().to_string()],
                Input::OpenUrl(_) => Vec::new(),
            };
            let mut args = vec!["-s", id, "shell", "input"];
            args.extend(words.iter().map(String::as_str));
            Ok(call(adb, &args, INPUT_TIMEOUT))
        }
        (Platform::Ios, Input::OpenUrl(url)) => {
            let xcrun = tools
                .xcrun
                .as_deref()
                .ok_or(DeviceError::MissingTool("xcrun"))?;
            check_url(url)?;
            Ok(call(xcrun, &["simctl", "openurl", id, url], INPUT_TIMEOUT))
        }
        (Platform::Ios, _) => Err(DeviceError::Refused(
            "iOS simulators take screenshots and Open URL only".into(),
        )),
    }
}

/// A URL with a scheme, no `file:` URL, never an option.
fn check_url(url: &str) -> Result<(), DeviceError> {
    let parsed =
        url::Url::parse(url).map_err(|e| DeviceError::Refused(format!("Not a URL: {e}")))?;
    if url.starts_with('-') || parsed.scheme() == "file" || url.chars().any(char::is_control) {
        return Err(DeviceError::Refused("This URL cannot be opened".into()));
    }
    Ok(())
}

fn run(call: Call) -> Result<Output, DeviceError> {
    crate::run_command(call.command, call.options).map_err(|e| DeviceError::Failed(e.to_string()))
}

/// Lists running devices with blocking commands (not on the GUI thread).
#[must_use]
pub fn list_blocking(tools: &Tools) -> Listing {
    let (calls, mut hints) = list_calls(tools);
    let mut devices = Vec::new();
    for (platform, call) in calls {
        match run(call).and_then(|output| parse_list(platform, &output)) {
            Ok(found) => devices.extend(found),
            Err(error) => hints.push(list_failure_hint(platform, &error)),
        }
    }
    Listing { devices, hints }
}

/// A PNG screenshot with blocking commands (not on the GUI thread).
pub fn screenshot_blocking(
    tools: &Tools,
    device: &Device,
    runtime: &Path,
) -> Result<Vec<u8>, DeviceError> {
    let (call, file) = screenshot_call(tools, device, runtime)?;
    match run(call) {
        Ok(output) => screenshot_bytes(output, file),
        Err(error) => {
            if let Some(file) = file {
                let _ = std::fs::remove_file(file);
            }
            Err(error)
        }
    }
}

/// Sends one input with a blocking command (not on the GUI thread).
pub fn input_blocking(tools: &Tools, device: &Device, input: &Input) -> Result<(), DeviceError> {
    run(input_call(tools, device, input)?).map(|_| ())
}
