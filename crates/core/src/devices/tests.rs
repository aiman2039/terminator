use super::*;
use std::path::PathBuf;

const ADB_FIXTURE: &str = "\
* daemon not running; starting now at tcp:5037
* daemon started successfully
List of devices attached
emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1
192.168.1.20:5555      offline transport_id:3
R58M123ABC             unauthorized usb:1-1 transport_id:2
-bad                   device model:Evil

";

const SIMCTL_FIXTURE: &str = r#"{
  "devices" : {
    "com.apple.CoreSimulator.SimRuntime.iOS-17-2" : [
      {"udid" : "6A1C2B9E-1234-4D8B-9F00-0123456789AB", "isAvailable" : true,
       "state" : "Booted", "name" : "iPhone 15"},
      {"udid" : "0000-SHUTDOWN", "state" : "Shutdown", "name" : "iPhone SE"}
    ],
    "com.apple.CoreSimulator.SimRuntime.watchOS-10-2" : []
  }
}"#;

fn android(state: &str) -> Device {
    Device {
        platform: Platform::Android,
        id: "emulator-5554".into(),
        name: "Pixel".into(),
        state: state.into(),
    }
}

fn ios() -> Device {
    Device {
        platform: Platform::Ios,
        id: "6A1C2B9E-1234".into(),
        name: "iPhone 15".into(),
        state: "Booted".into(),
    }
}

#[test]
fn adb_devices_list_keeps_states_models_and_skips_unsafe_serials() {
    let devices = parse_adb_devices(ADB_FIXTURE);
    let rows: Vec<(&str, &str, &str)> = devices
        .iter()
        .map(|d| (d.id.as_str(), d.name.as_str(), d.state.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("emulator-5554", "sdk gphone64 arm64", "device"),
            ("192.168.1.20:5555", "192.168.1.20:5555", "offline"),
            ("R58M123ABC", "R58M123ABC", "unauthorized"),
        ]
    );
    assert!(devices.first().is_some_and(Device::ready));
    assert!(!devices.iter().skip(1).any(Device::ready));
    assert_eq!(parse_adb_devices("List of devices attached\n\n").len(), 0);
}

#[test]
fn simctl_list_keeps_only_booted_simulators_with_their_runtime() {
    let devices = parse_simctl(SIMCTL_FIXTURE.as_bytes()).unwrap();
    assert_eq!(devices.len(), 1);
    let device = devices.first().unwrap();
    assert_eq!(device.platform, Platform::Ios);
    assert_eq!(device.id, "6A1C2B9E-1234-4D8B-9F00-0123456789AB");
    assert_eq!(device.name, "iPhone 15 (iOS 17.2)");
    assert!(device.ready());
    assert!(parse_simctl(b"not json").is_err());
    assert_eq!(parse_simctl(br#"{"devices": {}}"#).unwrap().len(), 0);
}

#[test]
fn clicks_map_to_device_pixels_through_the_shown_scale() {
    // A 1080x2400 screenshot shown at 270x600 points: a 4x scale.
    assert_eq!(
        map_point((135.0, 300.0), (270.0, 600.0), (1080, 2400)),
        Some((540, 1200))
    );
    assert_eq!(
        map_point((0.0, 0.0), (270.0, 600.0), (1080, 2400)),
        Some((0, 0))
    );
    // The far edge stays inside the screen.
    assert_eq!(
        map_point((270.0, 600.0), (270.0, 600.0), (1080, 2400)),
        Some((1079, 2399))
    );
    assert_eq!(map_point((-1.0, 5.0), (270.0, 600.0), (1080, 2400)), None);
    assert_eq!(map_point((5.0, 601.0), (270.0, 600.0), (1080, 2400)), None);
    assert_eq!(map_point((5.0, 5.0), (0.0, 600.0), (1080, 2400)), None);
    assert_eq!(map_point((5.0, 5.0), (270.0, 600.0), (0, 2400)), None);
    assert_eq!(
        map_point((f32::NAN, 5.0), (270.0, 600.0), (1080, 2400)),
        None
    );
}

#[test]
fn typed_text_is_escaped_for_the_device_shell_and_capped() {
    assert_eq!(escape_text("hello world").unwrap(), "'hello%sworld'");
    assert_eq!(
        escape_text("it's $HOME; rm").unwrap(),
        r"'it'\''s%s$HOME;%srm'"
    );
    assert!(escape_text("").is_err());
    assert!(escape_text("line\nbreak").is_err());
    assert!(escape_text("caf\u{e9}").is_err());
    assert!(escape_text("100%s").is_err());
    assert!(escape_text(&"a".repeat(MAX_TEXT)).is_ok());
    assert!(escape_text(&"a".repeat(MAX_TEXT + 1)).is_err());
}

#[test]
fn device_ids_never_become_options() {
    assert!(valid_id("emulator-5554"));
    assert!(valid_id("192.168.1.20:5555"));
    assert!(!valid_id("-s"));
    assert!(!valid_id(""));
    assert!(!valid_id("a b"));
    assert!(!valid_id("a;b"));
}

fn argv(call: &Call) -> Vec<String> {
    call.command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn input_commands_are_explicit_and_platform_checked() {
    let tools = Tools {
        adb: Some(PathBuf::from("/x/adb")),
        xcrun: Some(PathBuf::from("/x/xcrun")),
    };
    let tap = input_call(&tools, &android("device"), &Input::Tap(10, 20)).unwrap();
    assert_eq!(
        argv(&tap),
        ["-s", "emulator-5554", "shell", "input", "tap", "10", "20"]
    );
    let key = input_call(&tools, &android("device"), &Input::Key(Key::Back)).unwrap();
    assert_eq!(argv(&key).last().map(String::as_str), Some("4"));
    let text = input_call(&tools, &android("device"), &Input::Text("a b".into())).unwrap();
    assert_eq!(argv(&text).last().map(String::as_str), Some("'a%sb'"));
    assert!(input_call(&tools, &android("offline"), &Input::Tap(1, 1)).is_err());
    assert!(
        input_call(
            &tools,
            &android("device"),
            &Input::OpenUrl("https://a".into())
        )
        .is_err()
    );
    assert!(input_call(&tools, &ios(), &Input::Tap(1, 1)).is_err());
    let url = input_call(&tools, &ios(), &Input::OpenUrl("myapp://home".into())).unwrap();
    assert_eq!(
        argv(&url),
        ["simctl", "openurl", "6A1C2B9E-1234", "myapp://home"]
    );
    assert!(input_call(&tools, &ios(), &Input::OpenUrl("file:///etc/passwd".into())).is_err());
    assert!(input_call(&tools, &ios(), &Input::OpenUrl("not a url".into())).is_err());
    let none = Tools::default();
    assert!(matches!(
        input_call(&none, &android("device"), &Input::Tap(1, 1)),
        Err(DeviceError::MissingTool("adb"))
    ));
}

#[test]
fn missing_tools_give_hints_not_errors() {
    let listing = list_blocking(&Tools::default());
    assert_eq!(listing.devices.len(), 0);
    assert!(
        listing
            .hints
            .iter()
            .any(|hint| hint.contains("adb not found"))
    );
}

#[test]
fn png_size_reads_the_header_only_for_a_png() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend(1080u32.to_be_bytes());
    png.extend(2400u32.to_be_bytes());
    assert_eq!(png_size(&png), Some((1080, 2400)));
    assert_eq!(png_size(b"GIF89a"), None);
    assert_eq!(png_size(&png[..18]), None);
}

#[test]
fn consent_is_off_unless_the_preference_is_true() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!agents_allowed(dir.path()));
    let file = dir.path().join(crate::ui_preferences::FILE);
    std::fs::write(&file, r#"{"agent_device_control": false}"#).unwrap();
    assert!(!agents_allowed(dir.path()));
    std::fs::write(&file, r#"{"agent_device_control": true}"#).unwrap();
    assert!(agents_allowed(dir.path()));
}

#[test]
fn agent_use_shows_for_a_minute_and_screenshots_are_private_and_pruned() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(recent_agent_use(dir.path(), crate::now()), None);
    mark_agent_use(dir.path(), "emulator-5554", "device_tap").unwrap();
    let now = crate::now();
    let seen = recent_agent_use(dir.path(), now).unwrap();
    assert_eq!(seen.device, "emulator-5554");
    assert_eq!(
        recent_agent_use(dir.path(), now + AGENT_CHIP_SECS + 1),
        None
    );
    #[cfg(unix)]
    let mut last = PathBuf::new();
    for _ in 0..4 {
        let shot = save_screenshot(dir.path(), "emulator-5554", b"png", 2).unwrap();
        #[cfg(unix)]
        {
            last = shot;
        }
        #[cfg(not(unix))]
        let _ = shot;
    }
    let shots = std::fs::read_dir(dir.path().join("devices/shots"))
        .unwrap()
        .count();
    assert_eq!(shots, 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&last).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

/// A fake `adb` on an explicit PATH in a temporary folder: it records its
/// arguments and prints a fixture, so the real command lines run end to end.
#[cfg(unix)]
#[test]
fn fake_adb_on_path_lists_screenshots_and_taps() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("argv.log");
    let png = dir.path().join("shot.png");
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend(4u32.to_be_bytes());
    bytes.extend(8u32.to_be_bytes());
    std::fs::write(&png, &bytes).unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{log}'\ncase \"$1\" in\n  devices) printf 'List of devices attached\\nemulator-5554 device model:Pixel_8\\n' ;;\n  -s) if [ \"$3\" = exec-out ]; then cat '{png}'; fi ;;\nesac\n",
        log = log.display(),
        png = png.display()
    );
    let adb = dir.path().join("adb");
    std::fs::write(&adb, script).unwrap();
    std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tools = Tools::locate_in(&[dir.path().to_path_buf()]);
    assert_eq!(tools.adb.as_deref(), Some(adb.as_path()));
    let listing = list_blocking(&tools);
    let device = listing.devices.first().unwrap().clone();
    assert_eq!(device.name, "Pixel 8");
    let shot = screenshot_blocking(&tools, &device, dir.path()).unwrap();
    assert_eq!(png_size(&shot), Some((4, 8)));
    input_blocking(&tools, &device, &Input::Tap(2, 3)).unwrap();
    input_blocking(&tools, &device, &Input::Key(Key::Home)).unwrap();
    let recorded = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        recorded.lines().collect::<Vec<_>>(),
        [
            "devices -l",
            "-s emulator-5554 exec-out screencap -p",
            "-s emulator-5554 shell input tap 2 3",
            "-s emulator-5554 shell input keyevent 3",
        ]
    );
    for word in ["kill-server", "install", "boot", "emu", "erase"] {
        assert!(
            !recorded.split_whitespace().any(|arg| arg == word),
            "{word} was run"
        );
    }
}

/// xcrun of the Command Line Tools has no simctl: the panel says to
/// install Xcode instead of showing the raw xcrun error.
#[test]
fn missing_simctl_shows_an_install_xcode_hint() {
    let error = DeviceError::Failed(
        "Command failed (exit status: 72): xcrun: error: unable to find utility \"simctl\", not a developer tool or in PATH".into(),
    );
    let hint = list_failure_hint(Platform::Ios, &error);
    assert!(hint.starts_with("iOS: simctl not found"), "{hint}");
    assert!(hint.contains("Install Xcode"), "{hint}");
    let other = list_failure_hint(Platform::Ios, &DeviceError::Failed("timed out".into()));
    assert_eq!(other, "iOS: timed out");
    let android = list_failure_hint(Platform::Android, &DeviceError::Failed("x".into()));
    assert_eq!(android, "Android: x");
}
