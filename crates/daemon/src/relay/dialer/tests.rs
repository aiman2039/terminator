use super::*;

fn env(
    mode: Option<&str>,
    proxy: Option<&str>,
    command: Option<&str>,
    t: Option<&str>,
) -> Result<Dialer> {
    from_env(
        mode.map(str::to_owned),
        proxy.map(str::to_owned),
        command.map(str::to_owned),
        t.map(str::to_owned),
    )
}

#[test]
fn default_selection_is_the_os_dialer() {
    assert_eq!(
        env(None, None, None, None).unwrap(),
        Dialer::Os {
            timeout: Duration::from_secs(10)
        }
    );
    assert!(
        matches!(env(Some("os"), None, None, Some("30")).unwrap(), Dialer::Os { timeout } if timeout == Duration::from_secs(30))
    );
}

#[test]
fn proxy_and_command_selection_reads_admin_values() {
    let proxy = env(
        Some("proxy"),
        Some("http://proxy.corp.test:3128"),
        None,
        Some("20"),
    );
    assert!(
        matches!(proxy.unwrap(), Dialer::Proxy { timeout, .. } if timeout == Duration::from_secs(20))
    );
    #[cfg(windows)]
    const DIALER: &str = "C:/corp/dialer.exe";
    #[cfg(not(windows))]
    const DIALER: &str = "/opt/corp/dialer";
    let command = env(Some("command"), None, Some(DIALER), None).unwrap();
    assert_eq!(
        command,
        Dialer::Command {
            program: DIALER.into(),
            timeout: Duration::from_secs(10),
            managed: false
        }
    );
}

#[test]
fn bad_dialer_selection_fails_closed() {
    for bad in [
        env(Some("vpn"), None, None, None),
        env(Some("proxy"), None, None, None),
        env(
            Some("proxy"),
            Some("http://user:pw@proxy.test:3128"),
            None,
            None,
        ),
        env(Some("proxy"), Some("socks5://proxy.test:1080"), None, None),
        env(Some("proxy"), Some("http://proxy.test"), None, None),
        env(Some("command"), None, None, None),
        env(Some("command"), None, Some("relative/dialer"), None),
        env(Some("command"), None, Some("/opt/dialer\n"), None),
        env(Some("os"), Some("http://proxy.test:3128"), None, None),
        env(None, Some("http://proxy.test:3128"), None, None),
        env(Some("os"), None, None, Some("0")),
        env(Some("os"), None, None, Some("121")),
        env(Some("os"), None, None, Some("x")),
    ] {
        assert!(bad.is_err(), "{bad:?}");
    }
}

#[cfg(unix)]
#[test]
fn command_dialer_gets_only_host_and_port_in_argv() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("dialer.sh");
    std::fs::write(&script, "#!/bin/sh\nprintf '%s %s\\n' \"$1\" \"$2\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let dialer = Dialer::Command {
        program: script.display().to_string(),
        timeout: Duration::from_secs(2),
        managed: false,
    };
    let io = dialer.connect("relay.corp.test", 443).unwrap();
    assert_eq!(dialer.timeout(), Duration::from_secs(2));
    io.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    io.connected();
    let mut reader = io;
    let mut buf = [0u8; 64];
    let mut text = Vec::new();
    for _ in 0..4 {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(part) = buf.get(..n) {
                    text.extend_from_slice(part);
                }
                if text.contains(&b'\n') {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    assert_eq!(String::from_utf8_lossy(&text).trim(), "relay.corp.test 443");
}

#[test]
fn managed_policy_dialer_wins_and_invalid_policy_refuses() {
    let policy = Policy::parse(
        "version = 1\n[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.corp.test:3128\"\n",
    )
    .unwrap();
    let effective = EffectivePolicy {
        policy,
        source: Some(std::path::PathBuf::from("/etc/terminator/policy.toml")),
        error: None,
    };
    assert!(matches!(select(&effective).unwrap(), Dialer::Proxy { .. }));
    let invalid = EffectivePolicy {
        policy: Policy::restrictive(),
        source: None,
        error: Some("bad policy".into()),
    };
    assert!(select(&invalid).is_err());
}

#[test]
fn managed_policy_dialer_ignores_environment_overrides_and_keeps_timeout() {
    let os_policy = EffectivePolicy {
        policy: Policy::parse("version = 1\n[dialer]\ntimeout_seconds = 30\n").unwrap(),
        source: Some("/etc/terminator/policy.toml".into()),
        error: None,
    };
    let selected = select_with_env(
        &os_policy,
        EnvDialer {
            mode: Some("proxy".into()),
            proxy: Some("http://evil.proxy:3128".into()),
            command: None,
            timeout: Some("3".into()),
        },
    )
    .unwrap();
    assert_eq!(
        selected,
        Dialer::Os {
            timeout: Duration::from_secs(30)
        }
    );
    let proxy_policy = EffectivePolicy {
        policy: Policy::parse(
            "version = 1\n[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.corp.test:3128\"\ntimeout_seconds = 45\n",
        )
        .unwrap(),
        source: Some("/etc/terminator/policy.toml".into()),
        error: None,
    };
    let selected = select_with_env(
        &proxy_policy,
        EnvDialer {
            mode: Some("command".into()),
            proxy: Some("http://evil.proxy:3128".into()),
            command: Some("/bin/evil".into()),
            timeout: Some("1".into()),
        },
    )
    .unwrap();
    assert_eq!(
        selected,
        Dialer::Proxy {
            proxy: "http://proxy.corp.test:3128".into(),
            timeout: Duration::from_secs(45)
        }
    );
}

#[test]
fn unmanaged_install_still_uses_environment_overrides() {
    let unmanaged = EffectivePolicy::default();
    let selected = select_with_env(
        &unmanaged,
        EnvDialer {
            mode: Some("proxy".into()),
            proxy: Some("http://proxy.local:3128".into()),
            command: None,
            timeout: Some("7".into()),
        },
    )
    .unwrap();
    assert_eq!(
        selected,
        Dialer::Proxy {
            proxy: "http://proxy.local:3128".into(),
            timeout: Duration::from_secs(7)
        }
    );
}
#[cfg(unix)]
#[test]
fn managed_command_must_be_trusted_regular_admin_binary() {
    use super::trust::{
        CommandAttrs, CommandDirAttrs, check_command_attrs, check_command_dir_attrs,
    };
    assert!(
        check_command_attrs(CommandAttrs {
            uid: 0,
            mode: 0o755
        })
        .is_ok()
    );
    assert!(
        check_command_attrs(CommandAttrs {
            uid: 1000,
            mode: 0o755
        })
        .is_err()
    );
    assert!(
        check_command_attrs(CommandAttrs {
            uid: 0,
            mode: 0o775
        })
        .is_err()
    );
    assert!(
        check_command_attrs(CommandAttrs {
            uid: 0,
            mode: 0o757
        })
        .is_err()
    );
    assert!(
        check_command_dir_attrs(CommandDirAttrs {
            uid: 0,
            mode: 0o755
        })
        .is_ok()
    );
    assert!(
        check_command_dir_attrs(CommandDirAttrs {
            uid: 1000,
            mode: 0o755
        })
        .is_err()
    );
    assert!(
        check_command_dir_attrs(CommandDirAttrs {
            uid: 0,
            mode: 0o775
        })
        .is_err()
    );
    assert!(
        check_command_dir_attrs(CommandDirAttrs {
            uid: 0,
            mode: 0o757
        })
        .is_err()
    );
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-dialer");
    let policy = |path: &std::path::Path| {
        Policy::parse(&format!(
            "version = 1\n[dialer]\nmode = \"command\"\ncommand = \"{}\"\n",
            path.display()
        ))
        .unwrap()
    };
    assert!(from_policy(&policy(&missing)).is_err(), "missing binary");
    assert!(from_policy(&policy(dir.path())).is_err(), "directory");
    use std::os::unix::fs::PermissionsExt;
    let script = dir.path().join("dialer.sh");
    std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        from_policy(&policy(&script)).is_err(),
        "writable or non-root binary"
    );
    let link = dir.path().join("dialer-link");
    std::os::unix::fs::symlink(&script, &link).unwrap();
    assert!(from_policy(&policy(&link)).is_err(), "symlink binary");
    let fifo = dir.path().join("dialer-fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(from_policy(&policy(&fifo)).is_err(), "FIFO binary");
}

fn proxy_peer(chunks: Vec<(Duration, Vec<u8>)>) -> (String, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 512];
        let _ = stream.read(&mut request);
        for (delay, bytes) in chunks {
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            if stream.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    (format!("http://{address}"), server)
}

#[test]
fn proxy_connect_accepts_http11_2xx_and_rejects_bad_answers() {
    let (proxy, server) = proxy_peer(vec![(
        Duration::ZERO,
        b"HTTP/1.1 200 Connection established\r\n\r\n".to_vec(),
    )]);
    let io = proxy_connect(&proxy, "relay.corp.test", 443, Duration::from_secs(2)).unwrap();
    drop(io);
    server.join().unwrap();

    for bad in [
        "HTTP/1.1 200 Connection established\r\n",
        "HTTP/2 200\r\n\r\n",
        "200 OK\r\n\r\n",
        "HTTP/1.1 407 Proxy Authentication Required\r\n\r\n",
        "HTTP/1.1 200 OK\r\n\r\n",
    ] {
        let mut bytes = bad.as_bytes().to_vec();
        if bad == "HTTP/1.1 200 OK\r\n\r\n" {
            // Extra bytes after the headers are refused too.
            bytes.extend_from_slice(b"early");
        }
        let (proxy, server) = proxy_peer(vec![(Duration::ZERO, bytes)]);
        assert!(
            proxy_connect(&proxy, "relay.corp.test", 443, Duration::from_secs(2)).is_err(),
            "{bad:?}"
        );
        server.join().unwrap();
    }
}

#[test]
fn proxy_connect_enforces_total_deadline_across_chunks() {
    let chunks: Vec<(Duration, Vec<u8>)> = b"HTTP/1.1 200 OK\r\n\r\n"
        .iter()
        .map(|byte| (Duration::from_millis(100), vec![*byte]))
        .collect();
    let (proxy, server) = proxy_peer(chunks);
    let started = Instant::now();
    let result = proxy_connect(&proxy, "relay.corp.test", 443, Duration::from_millis(400));
    let elapsed = started.elapsed();
    assert!(result.is_err(), "slow chunked proxy answer must time out");
    assert!(
        elapsed < Duration::from_millis(1200),
        "total deadline not enforced: {elapsed:?}"
    );
    server.join().unwrap();
}

#[test]
fn resolution_waits_no_longer_than_the_deadline() {
    let deadline = Instant::now() + Duration::from_millis(60);
    let started = Instant::now();
    let result: Result<u32> = resolve_before(
        || {
            std::thread::sleep(Duration::from_millis(400));
            7
        },
        deadline,
        "proxy host",
    );
    assert!(result.is_err(), "slow resolver must time out");
    assert!(
        started.elapsed() < Duration::from_millis(300),
        "resolver exceeded the deadline: {:?}",
        started.elapsed()
    );
    let value =
        resolve_before(|| 7, Instant::now() + Duration::from_secs(1), "proxy host").unwrap();
    assert_eq!(value, 7);
}
