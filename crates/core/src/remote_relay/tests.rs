use super::*;

#[test]
fn relay_is_off_by_default_with_the_public_relay_and_no_notice_text() {
    let settings = crate::Settings::default();
    assert!(!settings.remote_relay.enabled);
    assert!(!settings.remote_relay.include_text);
    assert_eq!(settings.remote_relay.relay_url, DEFAULT_RELAY_URL);
    let old: crate::Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(old.remote_relay, Options::default());
}

#[test]
fn saved_placeholder_relay_moves_to_the_public_relay() {
    let mut settings = crate::Settings::default();
    settings.remote_relay.relay_url = LEGACY_DEFAULT_RELAY_URL.to_owned();
    let saved = serde_json::to_value(&settings).unwrap();
    let loaded: crate::Settings = serde_json::from_value(saved).unwrap();
    assert_eq!(loaded.remote_relay.relay_url, DEFAULT_RELAY_URL);

    let custom = Options {
        relay_url: "wss://relay.example.com".into(),
        ..Options::default()
    };
    let saved = serde_json::to_value(&custom).unwrap();
    let loaded: Options = serde_json::from_value(saved).unwrap();
    assert_eq!(loaded.relay_url, "wss://relay.example.com");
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

#[test]
fn relay_url_rejects_private_hosts_bad_paths_and_credentials() {
    let mut options = Options {
        enabled: true,
        relay_url: String::new(),
        include_text: false,
        terminal: false,
    };
    for bad in [
        "wss://localhost",
        "wss://localhost./relay",
        "wss://app.localhost",
        "wss://127.0.0.1",
        "wss://127.1",
        "wss://127.0.1",
        "wss://2130706433",
        "wss://0x7f000001",
        "wss://0177.0.0.1",
        "wss://127.1.2.3:8443",
        "wss://0.0.0.0",
        "wss://10.0.0.1",
        "wss://172.16.0.1",
        "wss://192.168.1.1",
        "wss://100.64.0.1",
        "wss://169.254.10.1",
        "wss://224.0.0.1",
        "wss://[::1]",
        "wss://[::]",
        "wss://[fe80::1]",
        "wss://[fc00::1]",
        "wss://[fd12::1]",
        "wss://[ff02::1]",
        "wss://[2001:db8::1]",
        "wss://[::ffff:127.0.0.1]",
        "wss://user:pass@relay.example.com",
        "wss://relay.example.com/?x=1",
        "wss://relay.example.com/#frag",
        "wss://relay.example.com/a/../b",
        "wss://relay.example.com:0",
        "wss://relay.example.com/back\\slash",
        &format!("wss://relay.example.com/{}", "a".repeat(600)),
    ] {
        options.relay_url = bad.into();
        assert!(options.problem().is_some(), "{bad}");
    }
    for good in [
        "wss://relay.example.com:8443/base",
        "wss://1.1.1.1",
        "wss://[2606:4700:4700::1111]",
    ] {
        options.relay_url = good.into();
        assert_eq!(options.problem(), None, "{good}");
    }
}

#[test]
fn blocked_resolved_ip_covers_loopback_link_local_unspecified_and_mapped() {
    use std::net::IpAddr;
    for bad in [
        "127.0.0.1",
        "169.254.1.1",
        "0.0.0.0",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "100.64.0.1",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "::",
        "fe80::1",
        "fc00::1",
        "fd12::1",
        "fec0::1",
        "ff02::1",
        "2001:db8::1",
        "::ffff:127.0.0.1",
    ] {
        let ip: IpAddr = bad.parse().unwrap();
        assert!(blocked_resolved_ip(ip), "{bad}");
    }
    for good in ["1.1.1.1", "8.8.8.8", "2001:4860:4860::8888"] {
        let ip: IpAddr = good.parse().unwrap();
        assert!(!blocked_resolved_ip(ip), "{good}");
    }
}
