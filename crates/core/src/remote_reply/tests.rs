use super::*;

#[test]
fn remote_reply_is_off_by_default_and_hides_notice_text() {
    let settings = crate::Settings::default();
    assert!(!settings.remote_reply.enabled);
    assert!(!settings.remote_reply.include_text);
    assert_eq!(settings.remote_reply.port, DEFAULT_PORT);
    let old: crate::Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(old.remote_reply, Options::default());
}

#[test]
fn enabled_remote_reply_needs_a_valid_port_and_host_names() {
    let mut settings = crate::Settings::default();
    settings.remote_reply.port = 80;
    assert!(settings.validate().is_ok(), "off saves leftovers");
    settings.remote_reply.enabled = true;
    assert!(settings.validate().is_err());
    settings.remote_reply.port = 8787;
    assert!(settings.validate().is_ok());
    settings.remote_reply.hosts = vec!["laptop.tail.ts.net".into()];
    assert!(settings.validate().is_ok());
    settings.remote_reply.hosts = vec!["evil host/".into()];
    assert!(settings.validate().is_err());
}

#[test]
fn only_loopback_and_tunnel_hosts_are_allowed() {
    let options = Options {
        hosts: vec!["Laptop.ts.net".into()],
        ..Options::default()
    };
    assert!(options.host_allowed("127.0.0.1:8787"));
    assert!(options.host_allowed("localhost:8787"));
    assert!(options.host_allowed("laptop.ts.net"));
    assert!(options.host_allowed("laptop.ts.net:443"));
    assert!(!options.host_allowed("127.0.0.1:9999"));
    assert!(!options.host_allowed("attacker.example"));
    assert!(!options.host_allowed("laptop.ts.net.attacker.example"));
    assert!(!options.host_allowed(""));
}

#[test]
fn reply_text_is_one_line_without_control_characters() {
    assert_eq!(clean_reply("yes\r\n\x1b[2~").as_deref(), Some("yes[2~"));
    assert_eq!(
        clean_reply("yes\u{202e}\u{2066}\u{200f} now\u{2028}").as_deref(),
        Some("yes now")
    );
    assert_eq!(clean_reply("\n\t"), None);
    assert_eq!(
        clean_reply(&"a".repeat(MAX_REPLY_BYTES)).map(|t| t.len()),
        Some(2048)
    );
    assert_eq!(clean_reply(&"a".repeat(MAX_REPLY_BYTES + 1)), None);
}

#[test]
fn pairing_codes_are_redacted_in_debug_output() {
    let reply = Reply::Pairing {
        code: Secret::new("ABCD2345".into()),
        expires: 1,
    };
    assert!(!format!("{reply:?}").contains("ABCD2345"));
}
