#[cfg(unix)]
use super::file::{DirAttrs, FileAttrs, check_dir_attrs, check_file_attrs};
use super::file::{PolicyCache, SourceSpec, read_checked};
use super::*;
use crate::remote_relay::Options as RelayOptions;
use std::time::{Duration, Instant};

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
        "[relay]\nmanaged_url = \"ws://relay.test\"\n",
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
    #[cfg(windows)]
    const DIALER: &str = "C:/Program Files/corp/corp-dialer.exe";
    #[cfg(not(windows))]
    const DIALER: &str = "/usr/local/bin/corp-dialer";
    let command = managed(&format!(
        "version = 1\n[dialer]\nmode = \"command\"\ncommand = \"{DIALER}\"\n"
    ));
    assert_eq!(command.dialer.timeout(), std::time::Duration::from_secs(10));
}

#[test]
fn relay_rules_use_canonical_url_and_host_comparison() {
    let policy = managed(
        "version = 1\n[relay]\nmanaged_url = \"wss://relay.corp.test/base\"\ndeny_hosts = [\"blocked.corp.test\"]\ndeny_urls = [\"wss://denied.corp.test:443/private/\"]\n",
    );
    for same in [
        "wss://relay.corp.test/base",
        "wss://RELAY.CORP.TEST/base/",
        "wss://relay.corp.test.:443/base",
        "wss://relay.corp.test:443/base/",
    ] {
        assert!(policy.relay_allowed(same), "{same}");
    }
    for other in [
        "wss://relay.corp.test/base/other",
        "wss://relay.corp.test:8443/base",
        "wss://evil.relay.corp.test/base",
    ] {
        assert!(!policy.relay_allowed(other), "{other}");
    }
    for denied in [
        "wss://BLOCKED.corp.test",
        "wss://blocked.corp.test.:443/",
        "wss://blocked.corp.test:8443/path",
    ] {
        assert!(!policy.relay_allowed(denied), "{denied}");
    }
    assert!(!policy.relay_allowed("wss://denied.corp.test/private"));
    assert!(!policy.relay_allowed("wss://DENIED.CORP.TEST.:443/private/"));

    let allowed = managed(
        "version = 1\n[relay]\nallow_hosts = [\"relay.corp.test.\"]\nallow_urls = [\"wss://other.corp.test/base\"]\n",
    );
    for ok in [
        "wss://RELAY.CORP.TEST.:443/",
        "wss://relay.corp.test:8443/any",
        "wss://OTHER.corp.test:443/base/",
    ] {
        assert!(allowed.relay_allowed(ok), "{ok}");
    }
    assert!(!allowed.relay_allowed("wss://other.corp.test/other"));
    assert!(!allowed.relay_allowed("wss://sub.relay.corp.test/"));
}

#[test]
fn plain_websocket_relays_never_match_policy_rules() {
    let allowed = managed(
        "version = 1\n[relay]\nallow_hosts = [\"relay.corp.test\"]\ndeny_hosts = [\"blocked.corp.test\"]\n",
    );
    assert!(allowed.relay_allowed("wss://relay.corp.test/base"));
    for plain in [
        "ws://relay.corp.test/base",
        "ws://relay.corp.test:443/base",
        "ws://blocked.corp.test/",
        "WS://relay.corp.test",
    ] {
        assert!(!allowed.relay_allowed(plain), "{plain}");
    }
    let denied = managed("version = 1\n[relay]\ndeny_hosts = [\"blocked.corp.test\"]\n");
    assert!(!denied.relay_allowed("ws://blocked.corp.test"));
    assert!(!denied.relay_allowed("ws://other.corp.test"));
}

#[test]
fn debug_loopback_ws_needs_the_switch_and_an_unconflicting_policy() {
    let open = managed("version = 1\n");
    for good in [
        "ws://127.0.0.1:8787",
        "ws://127.0.0.1:8787/",
        "ws://127.0.0.1:8787/base",
    ] {
        assert!(open.relay_allowed_with_loopback(good, true), "{good}");
        assert!(!open.relay_allowed_with_loopback(good, false), "{good}");
    }
    for bad in [
        "ws://localhost:8787",
        "ws://127.0.0.2:8787",
        "ws://127.0.0.1:0",
        "ws://127.0.0.1:99999",
        "ws://127.0.0.1:8787/?q",
        "WS://127.0.0.1:8787",
        "ws://127.0.0.1:8787/a@b",
    ] {
        assert!(
            !open.relay_allowed_with_loopback(bad, true),
            "not exact loopback: {bad}"
        );
    }
    let pinned = managed("version = 1\n[relay]\nmanaged_url = \"wss://relay.corp.test\"\n");
    assert!(!pinned.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
    let allow_other = managed("version = 1\n[relay]\nallow_hosts = [\"relay.corp.test\"]\n");
    assert!(!allow_other.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
    let allow_loopback = managed("version = 1\n[relay]\nallow_hosts = [\"127.0.0.1\"]\n");
    assert!(allow_loopback.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
    let allow_url = managed("version = 1\n[relay]\nallow_urls = [\"wss://127.0.0.1:8787\"]\n");
    assert!(allow_url.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
    assert!(!allow_url.relay_allowed_with_loopback("ws://127.0.0.1:8788", true));
    let denied_host = managed("version = 1\n[relay]\ndeny_hosts = [\"127.0.0.1\"]\n");
    assert!(!denied_host.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
    let denied_url = managed("version = 1\n[relay]\ndeny_urls = [\"wss://127.0.0.1:8787\"]\n");
    assert!(!denied_url.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
    let disabled = managed("version = 1\n[relay]\ndisabled = true\n");
    assert!(!disabled.relay_allowed_with_loopback("ws://127.0.0.1:8787", true));
}

#[test]
fn policy_file_checks_reject_symlinks_and_non_regular_files() {
    let dir = tempfile::tempdir().unwrap();
    let policy = dir.path().join("policy.toml");
    std::fs::write(&policy, "version = 1\n").unwrap();
    assert!(read_checked(&policy, Trust::Unchecked).unwrap().is_some());
    let directory = read_checked(dir.path(), Trust::Unchecked);
    assert!(matches!(directory, Err(PolicyError::NotRegular)));

    #[cfg(unix)]
    {
        let broken = dir.path().join("broken-policy.toml");
        std::os::unix::fs::symlink(dir.path().join("missing.toml"), &broken).unwrap();
        let effective = EffectivePolicy::load_optional(&broken);
        assert!(effective.managed());
        assert!(
            effective
                .error
                .as_deref()
                .is_some_and(|error| error.contains("symlink")),
            "{:?}",
            effective.error
        );
        let linked = dir.path().join("linked-policy.toml");
        std::os::unix::fs::symlink(&policy, &linked).unwrap();
        let effective = EffectivePolicy::load_explicit(&linked);
        assert!(
            effective
                .error
                .as_deref()
                .is_some_and(|e| e.contains("symlink"))
        );
    }
}

#[cfg(unix)]
#[test]
fn policy_file_fifo_fails_at_once_as_non_regular() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("policy.fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let result = read_checked(&fifo, Trust::Unchecked);
    assert!(matches!(result, Err(PolicyError::NotRegular)), "{result:?}");
}

#[cfg(unix)]
#[test]
fn policy_folder_ownership_and_mode_checks() {
    assert!(matches!(
        check_dir_attrs(DirAttrs {
            uid: 1000,
            mode: 0o755
        }),
        Err(PolicyError::ParentOwner)
    ));
    assert!(matches!(
        check_dir_attrs(DirAttrs {
            uid: 0,
            mode: 0o775
        }),
        Err(PolicyError::ParentWritable)
    ));
    assert!(matches!(
        check_dir_attrs(DirAttrs {
            uid: 0,
            mode: 0o757
        }),
        Err(PolicyError::ParentWritable)
    ));
    assert!(
        check_dir_attrs(DirAttrs {
            uid: 0,
            mode: 0o755
        })
        .is_ok()
    );
}

#[cfg(unix)]
#[test]
fn policy_file_ownership_and_mode_checks() {
    assert!(matches!(
        check_file_attrs(FileAttrs {
            uid: 1000,
            mode: 0o644
        }),
        Err(PolicyError::Owner)
    ));
    assert!(matches!(
        check_file_attrs(FileAttrs {
            uid: 0,
            mode: 0o664
        }),
        Err(PolicyError::Writable)
    ));
    assert!(matches!(
        check_file_attrs(FileAttrs {
            uid: 0,
            mode: 0o646
        }),
        Err(PolicyError::Writable)
    ));
    assert!(
        check_file_attrs(FileAttrs {
            uid: 0,
            mode: 0o644
        })
        .is_ok()
    );
}

#[test]
fn policy_cache_serves_memory_and_refreshes_on_change_or_interval() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.toml");
    std::fs::write(&path, "version = 1\ndisable_terminal = true\n").unwrap();
    let mut cache = PolicyCache::default();
    let start = Instant::now();
    let first = cache.poll(
        SourceSpec {
            path: path.clone(),
            explicit: true,
            trust: Trust::Unchecked,
        },
        start,
        false,
    );
    assert!(first.policy.disable_terminal);
    std::fs::write(&path, "version = 1\ndisable_terminal = false\n").unwrap();
    let early = start.checked_add(Duration::from_millis(200)).unwrap();
    let cached = cache.poll(
        SourceSpec {
            path: path.clone(),
            explicit: true,
            trust: Trust::Unchecked,
        },
        early,
        false,
    );
    assert!(
        cached.policy.disable_terminal,
        "no refresh inside the interval"
    );
    let later = start.checked_add(Duration::from_secs(2)).unwrap();
    let fresh = cache.poll(
        SourceSpec {
            path: path.clone(),
            explicit: true,
            trust: Trust::Unchecked,
        },
        later,
        false,
    );
    assert!(!fresh.policy.disable_terminal, "metadata change refreshed");
    std::fs::remove_file(&path).unwrap();
    assert!(
        !cache.cached().policy.disable_terminal,
        "cached is memory only"
    );
    std::fs::write(&path, "version = 1\ndisable_template = true\n").unwrap();
    let forced = cache.poll(
        SourceSpec {
            path,
            explicit: true,
            trust: Trust::Unchecked,
        },
        later,
        true,
    );
    assert!(forced.error.is_some(), "forced refresh reads the bad file");
}

#[test]
fn effective_policy_summary_lists_all_restrictions() {
    let policy = managed(
        "version = 1\ndisable_phone_page = true\ndisable_terminal = true\ndisable_notice_text = true\nterminal_control_minutes = 15\n[relay]\ndisabled = true\nallow_hosts = [\"a.test\"]\ndeny_hosts = [\"b.test\"]\n[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.test:3128\"\ntimeout_seconds = 20\n",
    );
    let effective = EffectivePolicy {
        policy,
        source: Some(PathBuf::from("/etc/terminator/policy.toml")),
        error: None,
    };
    let lines = effective.summary_lines().join("\n");
    for expected in [
        "Relay: disabled",
        "Allowed relay hosts: a.test",
        "Denied relay hosts: b.test",
        "Phone page: disabled",
        "iPhone terminal access: disabled",
        "Full control expires after 15 minutes",
        "Notice text in apps and pushes: disabled",
        "Relay dialer: HTTP CONNECT proxy",
        "Policy file: /etc/terminator/policy.toml",
    ] {
        assert!(lines.contains(expected), "{expected} missing in\n{lines}");
    }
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
