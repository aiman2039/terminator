use super::*;
#[test]
fn directory_reply_from_older_daemon_is_complete() {
    let old = r#"{"Directory":{"path":"src","entries":[]}}"#;
    let reply: Reply = serde_json::from_str(old).unwrap();
    assert_eq!(
        reply,
        Reply::Directory {
            path: "src".into(),
            entries: Vec::new(),
            truncated: false,
            skipped: 0,
        }
    );
}
#[test]
fn remote_paths_cannot_escape_or_become_local_roots() {
    for path in [
        "../file",
        "/tmp/local",
        "a/../../file",
        "a\\file",
        "a\nfile",
    ] {
        assert!(validate_relative(path).is_err(), "{path:?}");
    }
    assert!(validate_relative("path with spaces/café.txt").is_ok());
    let p = RemoteProject {
        id: "fixture".into(),
        name: "Fixture".into(),
        ssh: SshOptions {
            host: "127.0.0.1".into(),
            ..SshOptions::default()
        },
        root: "/workspace/project".into(),
        layout: serde_json::Value::Null,
        group: None,
        forwards: Vec::new(),
        last_connected: 0,
        command_timeout_seconds: None,
        mosh: false,
        shell_command: None,
        mosh_command: None,
        apps_command: None,
    };
    assert_ne!(p.identity_path(), std::path::PathBuf::from(&p.root));
    assert_eq!(
        p.absolute("src/main.rs").unwrap(),
        "/workspace/project/src/main.rs"
    );
    assert!(p.absolute("../local").is_err());
}
#[test]
fn host_timeout_is_optional_bounded_and_overrides_settings() {
    let mut p = RemoteProject {
        id: "fixture".into(),
        name: "Fixture".into(),
        ssh: SshOptions {
            host: "slow.example.com".into(),
            ..SshOptions::default()
        },
        root: "/home/me".into(),
        layout: serde_json::Value::Null,
        group: None,
        forwards: Vec::new(),
        last_connected: 0,
        command_timeout_seconds: None,
        mosh: false,
        shell_command: None,
        mosh_command: None,
        apps_command: None,
    };
    // Unset: older readers see the same JSON, and Settings decides.
    assert!(
        !serde_json::to_string(&p)
            .unwrap()
            .contains("command_timeout")
    );
    assert_eq!(
        p.command_timeout(),
        crate::ssh::current_tuning().command_timeout()
    );
    p.command_timeout_seconds = Some(90);
    assert!(p.validate().is_ok());
    assert_eq!(p.command_timeout(), std::time::Duration::from_secs(90));
    let json = serde_json::to_string(&p).unwrap();
    let back: RemoteProject = serde_json::from_str(&json).unwrap();
    assert_eq!(back.command_timeout_seconds, Some(90));
    for bad in [0, 4, 121] {
        p.command_timeout_seconds = Some(bad);
        assert!(p.validate().is_err(), "{bad}");
    }
}
#[test]
fn only_upload_and_download_start_transfers() {
    assert!(
        Operation::Upload {
            local: "/tmp/a".into(),
            remote_dir: String::new()
        }
        .starts_transfer()
    );
    assert!(
        Operation::Download {
            path: "a".into(),
            local: "/tmp/a".into()
        }
        .starts_transfer()
    );
    assert!(!Operation::TransferStatus { id: "x".into() }.starts_transfer());
    assert!(
        !Operation::List {
            path: String::new()
        }
        .starts_transfer()
    );
}
#[test]
fn group_defaults_to_none_and_is_omitted_when_unset() {
    let legacy = r#"{"id":"a","name":"A","ssh":{"host":"h"},"root":"/r"}"#;
    let mut p: RemoteProject = serde_json::from_str(legacy).unwrap();
    assert_eq!(p.group, None);
    assert!(p.validate().is_ok());
    assert!(!serde_json::to_string(&p).unwrap().contains("group"));
    p.group = Some("Prod".into());
    let back: RemoteProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back.group.as_deref(), Some("Prod"));
    p.group = Some(" Prod ".into());
    assert!(p.validate().is_err());
    assert_eq!(normalize_group(Some("  ")).unwrap(), None);
    assert_eq!(
        normalize_group(Some(" Prod ")).unwrap().as_deref(),
        Some("Prod")
    );
    assert!(normalize_group(Some("a\nb")).is_err());
}
#[test]
fn forwards_default_empty_are_omitted_and_validated_with_the_project() {
    let legacy = r#"{"id":"a","name":"A","ssh":{"host":"h"},"root":"/r"}"#;
    let mut p: RemoteProject = serde_json::from_str(legacy).unwrap();
    assert_eq!(p.forwards.len(), 0);
    assert!(!serde_json::to_string(&p).unwrap().contains("forwards"));
    let forward = Forward {
        local_port: 8080,
        remote_host: "localhost".into(),
        remote_port: 80,
        auto_start: true,
    };
    p.forwards = vec![forward.clone()];
    let back: RemoteProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back.forwards, vec![forward.clone()]);
    p.forwards.push(forward);
    assert!(p.validate().is_err());
}
