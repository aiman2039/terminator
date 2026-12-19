use super::*;
use crate::remote_relay::Options as RelayOptions;

fn managed(text: &str) -> Policy {
    Policy::parse(text).unwrap()
}

#[test]
fn unmanaged_defaults_change_no_shipping_setting() {
    let policy = Policy::default();
    let settings = Settings::default();
    let mut effective = settings.clone();
    policy.apply_to_settings(&mut effective);
    assert_eq!(effective, settings);
    assert!(!EffectivePolicy::default().managed());
}

#[test]
fn unknown_keys_and_bad_values_are_rejected() {
    for bad in [
        "version = 1\nunknown = true\n",
        "version = 2\n",
        "[relay]\ndisabled = true\nbogus = 1\n",
        "[relay]\nrequire_managed = true\n",
        "[relay]\nmanaged_url = \"http://relay.test\"\n",
        "[relay]\nallow_hosts = [\"bad host\"]\n",
        "[relay]\nmanaged_url = \"wss://a.test\"\ndeny_hosts = [\"a.test\"]\n",
        "[dialer]\nmode = \"proxy\"\nproxy = \"http://user:pw@proxy.test:3128\"\n",
        "[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.test\"\n",
        "[dialer]\nmode = \"command\"\ncommand = \"relative/dialer\"\n",
        "[dialer]\nmode = \"command\"\ncommand = \"/bin/dialer\"\ntimeout_seconds = 121\n",
        "version = 1\nterminal_control_minutes = 1441\n",
    ] {
        assert!(Policy::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn invalid_policy_file_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.toml");
    std::fs::write(&path, "version = 1\nunknown = true\n").unwrap();
    let effective = EffectivePolicy::load_explicit(&path);
    assert!(effective.managed());
    assert!(effective.error.is_some());
    assert!(effective.policy.relay.disabled);
    assert!(effective.policy.disable_phone_page);
    assert!(effective.policy.disable_terminal);
    assert!(effective.policy.disable_notice_text);

    let mut settings = Settings::default();
    settings.remote_relay.enabled = true;
    settings.remote_reply.enabled = true;
    settings.remote_relay.terminal = true;
    settings.remote_relay.include_text = true;
    effective.policy.apply_to_settings(&mut settings);
    assert!(!settings.remote_relay.enabled);
    assert!(!settings.remote_reply.enabled);
    assert!(!settings.remote_relay.terminal);
    assert!(!settings.remote_relay.include_text);
}

#[test]
fn missing_optional_policy_file_is_unmanaged() {
    let dir = tempfile::tempdir().unwrap();
    let effective = EffectivePolicy::load_optional(&dir.path().join("missing.toml"));
    assert!(!effective.managed());
    assert_eq!(effective.policy, Policy::default());
}

#[test]
fn explicit_missing_policy_file_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let effective = EffectivePolicy::load_explicit(&dir.path().join("missing.toml"));
    assert!(effective.managed());
    assert!(effective.error.is_some());
    assert!(effective.policy.relay.disabled);
}

#[test]
fn managed_relay_url_is_pinned_and_enforced() {
    let policy = managed(
        "version = 1\n[relay]\nrequire_managed = true\nmanaged_url = \"wss://relay.corp.test\"\n",
    );
    assert!(policy.relay_allowed("wss://relay.corp.test"));
    assert!(!policy.relay_allowed("wss://other.test"));
    let mut settings = Settings::default();
    settings.remote_relay.enabled = true;
    settings.remote_relay.relay_url = "wss://other.test".into();
    assert!(
        policy
            .forbidden_change(&Settings::default(), &settings)
            .is_some()
    );
    policy.apply_to_settings(&mut settings);
    assert_eq!(settings.remote_relay.relay_url, "wss://relay.corp.test");
    assert!(settings.remote_relay.enabled);
}

#[test]
fn allow_and_deny_lists_reject_unlisted_hosts() {
    let policy = managed(
        "version = 1\n[relay]\nallow_hosts = [\"relay.corp.test\"]\ndeny_hosts = [\"blocked.corp.test\"]\n",
    );
    assert!(policy.relay_allowed("wss://relay.corp.test/base"));
    assert!(!policy.relay_allowed("wss://relay.corp.test.evil.test"));
    assert!(!policy.relay_allowed("wss://blocked.corp.test"));
    let mut settings = Settings::default();
    settings.remote_relay.enabled = true;
    settings.remote_relay.relay_url = "wss://blocked.corp.test".into();
    assert!(
        policy
            .forbidden_change(&Settings::default(), &settings)
            .is_some()
    );
}

#[test]
fn feature_switches_force_remote_surfaces_off_and_refuse_edits() {
    let policy = managed(
        "version = 1\ndisable_phone_page = true\ndisable_terminal = true\ndisable_notice_text = true\n[relay]\ndisabled = true\n",
    );
    let current = Settings::default();
    let mut proposed = current.clone();
    proposed.remote_relay.enabled = true;
    assert!(policy.forbidden_change(&current, &proposed).is_some());
    let mut proposed = current.clone();
    proposed.remote_relay.terminal = true;
    assert!(policy.forbidden_change(&current, &proposed).is_some());
    let mut proposed = current.clone();
    proposed.remote_reply.enabled = true;
    assert!(policy.forbidden_change(&current, &proposed).is_some());
    for edit in [
        |s: &mut Settings| s.remote_relay.include_text = true,
        |s: &mut Settings| s.remote_reply.include_text = true,
        |s: &mut Settings| s.ntfy_options.include_text = true,
    ] {
        let mut proposed = current.clone();
        edit(&mut proposed);
        assert!(policy.forbidden_change(&current, &proposed).is_some());
    }
    let mut settings = current.clone();
    settings.remote_relay.include_text = true;
    settings.remote_reply.include_text = true;
    settings.ntfy_options.include_text = true;
    policy.apply_to_settings(&mut settings);
    assert!(!settings.remote_relay.include_text);
    assert!(!settings.remote_reply.include_text);
    assert!(!settings.ntfy_options.include_text);
}

#[test]
fn control_expiry_accepts_a_bounded_time() {
    let policy = managed("version = 1\nterminal_control_minutes = 30\n");
    assert_eq!(policy.terminal_control_minutes, 30);
    assert_eq!(managed("version = 1\n").terminal_control_minutes, 0);
}

#[test]
fn dialer_policy_validates_proxy_and_command_forms() {
    let proxy = managed(
        "version = 1\n[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.corp.test:3128\"\ntimeout_seconds = 20\n",
    );
    assert_eq!(proxy.dialer.timeout(), std::time::Duration::from_secs(20));
    let command = managed(
        "version = 1\n[dialer]\nmode = \"command\"\ncommand = \"/usr/local/bin/corp-dialer\"\n",
    );
    assert_eq!(command.dialer.timeout(), std::time::Duration::from_secs(10));
}

#[test]
fn apply_to_relay_options_honors_every_forced_field() {
    let policy = managed(
        "version = 1\ndisable_terminal = true\ndisable_notice_text = true\n[relay]\ndisabled = true\n",
    );
    let mut options = RelayOptions {
        enabled: true,
        relay_url: "wss://relay.test".into(),
        include_text: true,
        terminal: true,
    };
    policy.apply_to_relay_options(&mut options);
    assert!(!options.enabled);
    assert!(!options.include_text);
    assert!(!options.terminal);
}
