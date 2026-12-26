use super::*;

#[test]
fn detached_vnc_timeout_defaults_to_30_minutes_and_is_bounded() {
    let mut s = Settings::default();
    assert_eq!(s.vnc_detached_timeout_minutes, 30);
    s.vnc_detached_timeout_minutes = 0;
    assert!(s.validate().is_ok(), "0 keeps detached sessions");
    s.vnc_detached_timeout_minutes = 1441;
    assert!(s.validate().is_err());
    let old: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(
        old.vnc_detached_timeout_minutes, 30,
        "older saved settings get the default"
    );
}

#[test]
fn new_settings_defaults_include_editor_close_timeout() {
    let s = Settings::default();
    assert_eq!(s.editor_close_timeout_secs, 1);
}

#[test]
fn new_settings_defaults_include_diff_split_default() {
    let s = Settings::default();
    assert!(!s.diff_split_default);
}

#[test]
fn settings_serialization_round_trips_new_fields() {
    let s = Settings {
        editor_close_timeout_secs: 5,
        diff_split_default: true,
        ..Settings::default()
    };
    let json = serde_json::to_string(&s).unwrap();
    let restored: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.editor_close_timeout_secs, 5);
    assert!(restored.diff_split_default);
}
#[test]
fn ntfy_settings_default_off_validate_and_round_trip() {
    let mut settings: Settings = serde_json::from_str("{}").unwrap();
    assert!(!settings.ntfy_enabled);
    settings.ntfy_enabled = true;
    assert!(settings.validate().is_err());
    settings.ntfy_channel = "phone_123-test".into();
    settings.ntfy_machine = "My laptop".into();
    settings.validate().unwrap();
    let restored: Settings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert_eq!(restored, settings);
    for channel in ["https://ntfy.sh/topic", "a/b", "a?b", "a\nB", "has space"] {
        settings.ntfy_channel = channel.into();
        assert!(settings.validate().is_err());
    }
    settings.ntfy_channel = "valid".into();
    settings.ntfy_machine = "bad\nheader".into();
    assert!(settings.validate().is_err());
}

#[test]
fn disabled_ntfy_accepts_any_channel_and_machine_contents() {
    // Turning the toggle off must always save, even with leftover or
    // cleared field contents. Re-enabling still requires valid values.
    let mut settings = Settings::default();
    settings.validate().unwrap();
    settings.ntfy_channel = "has space!".into();
    settings.ntfy_machine = "bad\nheader".into();
    settings.validate().unwrap();
    settings.ntfy_channel.clear();
    settings.ntfy_machine.clear();
    settings.validate().unwrap();
    settings.ntfy_enabled = true;
    assert!(settings.validate().is_err());
    settings.ntfy_channel = "ok-channel_1".into();
    settings.ntfy_machine = "My laptop".into();
    settings.validate().unwrap();
}

#[test]
fn automatic_update_checks_default_on_and_round_trip() {
    assert!(Settings::default().automatic_update_checks);
    let parsed: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert!(parsed.automatic_update_checks);
    let off: Settings =
        serde_json::from_value(serde_json::json!({"automatic_update_checks": false})).unwrap();
    assert!(!off.automatic_update_checks);
    let encoded = serde_json::to_value(&off).unwrap();
    assert_eq!(encoded["automatic_update_checks"], false);
}

#[test]
fn notification_sound_defaults_on_and_round_trips() {
    assert!(Settings::default().notification_sound);
    let parsed: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert!(parsed.notification_sound);
    let off: Settings =
        serde_json::from_value(serde_json::json!({"notification_sound": false})).unwrap();
    assert!(!off.notification_sound);
    let encoded = serde_json::to_value(&off).unwrap();
    assert_eq!(encoded["notification_sound"], false);
}

#[test]
fn editor_mode_defaults_to_native_and_preserves_saved_embedded() {
    assert_eq!(Settings::default().editor_mode, EditorMode::Native);
    let saved: Settings =
        serde_json::from_value(serde_json::json!({"editor_mode": "Embedded"})).unwrap();
    assert_eq!(saved.editor_mode, EditorMode::Embedded);
}

#[test]
fn local_history_days_default_to_7_for_old_settings_and_are_bounded() {
    let old: Settings = serde_json::from_value(serde_json::json!({"history_days": 30})).unwrap();
    assert_eq!(old.local_history_days, 7);
    let mut s = Settings {
        local_history_days: 0,
        ..Settings::default()
    };
    assert!(s.validate().is_ok(), "0 turns recording off");
    s.local_history_days = 3651;
    assert!(s.validate().is_err());
}

#[test]
fn ntfy_server_and_click_must_be_web_urls_and_default_to_ntfy_sh() {
    let old: Settings = serde_json::from_value(serde_json::json!({"ntfy_enabled": false})).unwrap();
    assert_eq!(old.ntfy_options, NtfyOptions::default());
    assert_eq!(old.ntfy_endpoint(), "https://ntfy.sh");
    let mut s = Settings {
        ntfy_enabled: true,
        ntfy_channel: "phone".into(),
        ..Settings::default()
    };
    s.ntfy_options.server = "https://push.example.com/".into();
    s.ntfy_options.click = "https://example.com/x".into();
    assert!(s.validate().is_ok());
    assert_eq!(s.ntfy_endpoint(), "https://push.example.com");
    for bad in [
        "ftp://example.com",
        "not a url",
        "https://",
        "javascript:alert(1)",
    ] {
        s.ntfy_options.server = bad.into();
        assert!(s.validate().is_err(), "{bad}");
    }
    // A disabled toggle still saves whatever is in the fields.
    s.ntfy_enabled = false;
    assert!(s.validate().is_ok());
}

#[test]
fn local_history_limits_default_for_old_settings_and_are_bounded() {
    let old: Settings = serde_json::from_value(serde_json::json!({"history_days": 30})).unwrap();
    assert_eq!(old.local_history_mib, 512);
    assert_eq!(old.local_history_file_entries, 200);
    assert!(old.validate().is_ok());
    for (mib, file_entries) in [(0, 200), (65537, 200), (512, 0), (512, 10_001)] {
        let s = Settings {
            local_history_mib: mib,
            local_history_file_entries: file_entries,
            ..Settings::default()
        };
        assert!(s.validate().is_err(), "{mib} MiB, {file_entries} entries");
    }
}
