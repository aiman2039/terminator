use super::*;

#[test]
fn relay_is_off_by_default_with_a_placeholder_and_no_notice_text() {
    let settings = crate::Settings::default();
    assert!(!settings.remote_relay.enabled);
    assert!(!settings.remote_relay.include_text);
    assert_eq!(settings.remote_relay.relay_url, DEFAULT_RELAY_URL);
    let old: crate::Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(old.remote_relay, Options::default());
}

#[test]
fn enabled_relay_needs_a_wss_url() {
    let mut settings = crate::Settings::default();
    settings.remote_relay.relay_url = "http://relay.test".into();
    assert!(settings.validate().is_ok(), "off saves leftovers");
    settings.remote_relay.enabled = true;
    assert!(settings.validate().is_err());
    for good in [
        "wss://relay.example.com",
        "wss://relay.example.com:8443/base",
        DEFAULT_RELAY_URL,
    ] {
        settings.remote_relay.relay_url = good.into();
        assert!(settings.validate().is_ok(), "{good}");
    }
    for bad in [
        "ws://relay.example.com",
        "https://relay.example.com",
        "wss://",
        "wss://user@relay.example.com",
        "wss://relay.example.com/?q=1",
        "wss://bad host",
    ] {
        settings.remote_relay.relay_url = bad.into();
        assert!(settings.validate().is_err(), "{bad}");
    }
}

#[test]
fn plain_loopback_relay_is_refused_without_the_debug_switch() {
    assert!(std::env::var_os(DEV_LOOPBACK_ENV).is_none());
    assert!(!dev_loopback());
    let options = Options {
        enabled: true,
        relay_url: "ws://127.0.0.1:8787".into(),
        ..Options::default()
    };
    assert!(options.problem().is_some());
}

#[test]
fn debug_loopback_form_needs_a_port_and_a_plain_path() {
    assert_eq!(loopback_problem("ws://127.0.0.1:8787"), None);
    assert_eq!(loopback_problem("ws://127.0.0.1:8787/base"), None);
    for bad in [
        "ws://127.0.0.1:",
        "ws://127.0.0.1:0",
        "ws://127.0.0.1:99999",
        "ws://127.0.0.1:80x",
        "ws://127.0.0.1:8787/?q",
        "ws://127.0.0.1:8787/a@b",
    ] {
        assert!(loopback_problem(bad).is_some(), "{bad}");
    }
}

#[test]
fn pairing_url_is_redacted_in_debug_output() {
    let reply = Reply {
        status: Status::default(),
        pairing_url: Some(Secret::new("terminator://pair?s=SECRET".into())),
    };
    assert!(!format!("{reply:?}").contains("SECRET"));
}
