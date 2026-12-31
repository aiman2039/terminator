//! Gemini CLI, GitHub Copilot CLI, Factory Droid, Qwen Code and Connor installers.
use super::*;

fn run(home: &Path, kind: &str, remove: bool) -> PathBuf {
    install_at(InstallAtInput {
        home,
        kind,
        helper: Path::new("/tmp/space dir/hook"),
        remove,
        paths: &Paths::at(home.join("data")),
    })
    .unwrap()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn new_agent_installers_keep_user_settings_and_hooks_and_are_idempotent() {
    for kind in ["gemini", "droid", "qwen"] {
        let home = tempfile::tempdir().unwrap();
        let path = config_path(home.path(), kind).unwrap();
        atomic_write(
            &path,
            br#"{"theme":"dark","hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo mine"}]}]}}"#,
        )
        .unwrap();
        run(home.path(), kind, false);
        let once = fs::read_to_string(&path).unwrap();
        assert!(once.contains(MARKER), "{kind}");
        run(home.path(), kind, false);
        assert_eq!(once, fs::read_to_string(&path).unwrap(), "{kind}");
        assert!(installed(home.path(), kind));
        run(home.path(), kind, true);
        let after = read_json(&path);
        assert_eq!(after["theme"], "dark", "{kind}");
        assert!(after.to_string().contains("echo mine"), "{kind}");
        assert!(!after.to_string().contains(MARKER), "{kind}");
        let backups = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains("terminator-backup")
            })
            .count();
        assert!(backups >= 1, "{kind} keeps a backup");
    }
}

#[test]
fn remove_of_an_agent_never_installed_leaves_its_file_unchanged() {
    for kind in ["claude", "gemini", "codex", "cursor", "copilot", "opencode"] {
        let home = tempfile::tempdir().unwrap();
        let path = config_path(home.path(), kind).unwrap();
        let source = if kind == "codex" {
            "model = \"o3\"\n"
        } else {
            "{\"theme\":\"dark\"}"
        };
        atomic_write(&path, source.as_bytes()).unwrap();
        run(home.path(), kind, true);
        assert_eq!(fs::read_to_string(&path).unwrap(), source, "{kind}");
        let entries = fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(entries, 1, "{kind} wrote a backup");
    }
}

#[test]
fn gemini_hooks_print_json_and_use_millisecond_timeouts() {
    let home = tempfile::tempdir().unwrap();
    let path = run(home.path(), "gemini", false);
    assert!(path.ends_with(".gemini/settings.json"));
    let doc = read_json(&path);
    for event in [
        "SessionStart",
        "BeforeAgent",
        "AfterTool",
        "Notification",
        "AfterAgent",
        "SessionEnd",
    ] {
        let hook = &doc["hooks"][event][0]["hooks"][0];
        assert_eq!(hook["timeout"], 5000, "{event}");
        let command = hook["command"].as_str().unwrap();
        assert!(command.contains("event gemini"), "{event}");
        assert!(
            command.contains("printf '%s\\n' '{}'"),
            "{event}: Gemini parses stdout as JSON"
        );
    }
    assert!(
        doc["hooks"].get("PreToolUse").is_none(),
        "Claude names are not Gemini events"
    );
}

#[test]
fn copilot_hooks_use_vs_code_event_names_in_their_own_file() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), "copilot").unwrap();
    atomic_write(
        &path,
        br#"{"version":1,"hooks":{"sessionStart":[{"type":"command","bash":"echo mine"}]}}"#,
    )
    .unwrap();
    run(home.path(), "copilot", false);
    let doc = read_json(&path);
    assert_eq!(doc["version"], 1);
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "PostToolUse",
        "Stop",
        "notification",
    ] {
        let hook = &doc["hooks"][event][0];
        assert_eq!(hook["type"], "command");
        assert!(
            hook["bash"].as_str().unwrap().contains("event copilot"),
            "{event}"
        );
    }
    run(home.path(), "copilot", true);
    let doc = read_json(&path);
    assert_eq!(doc["hooks"]["sessionStart"][0]["bash"], "echo mine");
    assert!(doc["hooks"].get("Stop").is_none());
    assert!(doc["hooks"].get("notification").is_none());
    atomic_write(&path, br#"{"version":2,"hooks":{}}"#).unwrap();
    let refused = install_at(InstallAtInput {
        home: home.path(),
        kind: "copilot",
        helper: Path::new("/tmp/hook"),
        remove: false,
        paths: &Paths::at(home.path().join("data")),
    });
    assert!(refused.is_err(), "an unknown schema is left untouched");
}

fn parse_jsonc(text: &str) -> Value {
    jsonc_parser::parse_to_serde_value(text, &connor::parse_options()).unwrap()
}

#[test]
fn connor_hooks_keep_jsonc_comments_and_user_hooks() {
    let source = "// user comment\n{\n  // keep me\n  \"theme\": \"dark\",\n  \"hooks\": [\n    // user hook\n    { \"event\": \"turn_end\", \"command\": [\"echo\", \"mine\"] }\n  ]\n}\n";
    let argv = vec![
        "/tmp/space dir/hook".to_owned(),
        "event".to_owned(),
        "connor".to_owned(),
        "--data-dir".to_owned(),
        "/data".to_owned(),
        "--runtime-dir".to_owned(),
        "/runtime".to_owned(),
        MARKER.to_owned(),
    ];
    let once = connor::connor_config(source, &argv, false).unwrap();
    assert!(once.contains("// user comment"));
    assert!(once.contains("// keep me"));
    assert!(once.contains("// user hook"));
    let doc = parse_jsonc(&once);
    assert_eq!(doc["theme"], "dark");
    let hooks = doc["hooks"].as_array().unwrap();
    assert_eq!(hooks.len(), 10);
    let mine = hooks
        .iter()
        .find(|hook| hook["event"] == "turn_end" && hook["command"][0] == "echo")
        .expect("user hook kept");
    assert_eq!(mine["command"][1], "mine");
    for event in [
        "session_start",
        "user_prompt_submit",
        "pre_tool",
        "post_tool",
        "turn_end",
        "permission_request",
        "notification",
        "session_end",
        "pre_compact",
    ] {
        let hook = hooks
            .iter()
            .find(|hook| hook["event"] == event && hook["command"][1] == "event")
            .unwrap_or_else(|| panic!("missing {event}"));
        assert_eq!(hook["command"][0], "/tmp/space dir/hook");
        assert_eq!(hook["command"][2], "connor");
        assert_eq!(hook["command"][7], MARKER);
    }
    let twice = connor::connor_config(&once, &argv, false).unwrap();
    assert_eq!(once, twice);
    let removed = connor::connor_config(&twice, &argv, true).unwrap();
    assert!(removed.contains("// user comment") && removed.contains("// user hook"));
    assert!(!removed.contains(MARKER));
    let doc = parse_jsonc(&removed);
    assert_eq!(doc["hooks"].as_array().unwrap().len(), 1);
    assert_eq!(
        connor::connor_config(&removed, &argv, true).unwrap(),
        removed
    );
}

#[test]
fn connor_install_and_remove_round_trip_through_home_settings() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join(".connor/settings.jsonc");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    atomic_write(&path, b"// mine\n{\n  \"notify\": false\n}\n").unwrap();
    let helper = Path::new("/tmp/space dir/hook");
    let paths = Paths::at(home.path().join("data"));
    for _ in 0..2 {
        install_at(InstallAtInput {
            home: home.path(),
            kind: "connor",
            helper,
            remove: false,
            paths: &paths,
        })
        .unwrap();
    }
    let installed = fs::read_to_string(&path).unwrap();
    assert!(installed.contains("// mine"));
    assert!(installed.contains(MARKER));
    assert_eq!(parse_jsonc(&installed)["notify"], false);
    assert_eq!(
        parse_jsonc(&installed)["hooks"].as_array().unwrap().len(),
        9
    );
    assert!(installed.contains("/tmp/space dir/hook"));
    assert!(
        fs::read_to_string(config_path(home.path(), "connor").unwrap())
            .unwrap()
            .contains("pre_compact")
    );
    install_at(InstallAtInput {
        home: home.path(),
        kind: "connor",
        helper,
        remove: true,
        paths: &paths,
    })
    .unwrap();
    let removed = fs::read_to_string(&path).unwrap();
    assert!(removed.contains("// mine") && !removed.contains(MARKER));
    assert_eq!(parse_jsonc(&removed)["notify"], false);
}

#[test]
fn connor_creates_hooks_in_an_empty_settings_file() {
    let argv = vec![
        "/tmp/hook".to_owned(),
        "event".to_owned(),
        "connor".to_owned(),
        MARKER.to_owned(),
    ];
    let created = connor::connor_config("  \n", &argv, false).unwrap();
    let doc = parse_jsonc(&created);
    assert_eq!(doc["hooks"].as_array().unwrap().len(), 9);
    assert_eq!(doc["hooks"][0]["event"], "session_start");
    assert_eq!(doc["hooks"][0]["command"][3], MARKER);
    assert_eq!(connor::connor_config("  \n", &argv, true).unwrap(), "  \n");
}

#[test]
fn connor_hooks_escape_windows_paths() {
    let argv = vec![
        r#"C:\Users\me\new "dir"\hook.exe"#.to_owned(),
        MARKER.to_owned(),
    ];
    let once = connor::connor_config("{}", &argv, false).unwrap();
    let doc = parse_jsonc(&once);
    assert_eq!(doc["hooks"][0]["command"][0], argv[0].as_str());
    assert_eq!(connor::connor_config(&once, &argv, false).unwrap(), once);
}

/// Settings as older versions wrote them on Windows: managed paths have single
/// backslashes, one of them before the closing quote.
fn broken_windows_settings(user_hook: &str) -> String {
    let managed = |event: &str| {
        format!(
            r#"    {{ "event": "{event}", "command": ["C:\Users\me\hook.exe", "--data-dir", "C:\Users\me\data\", "{MARKER}"] }}"#
        )
    };
    format!(
        "// mine\n{{\n  \"theme\": \"dark\",\n  \"hooks\": [\n    {user_hook},\n{},\n{}\n  ]\n}}\n",
        managed("session_start"),
        managed("turn_end"),
    )
}

#[test]
fn connor_hooks_with_unescaped_windows_paths_are_repaired() {
    let user_hook = r#"{ "event": "turn_end", "command": ["C:\\mine\\a.exe"] }"#;
    let broken = broken_windows_settings(user_hook);
    let argv = vec![r"C:\Users\me\hook.exe".to_owned(), MARKER.to_owned()];

    let installed = connor::connor_config(&broken, &argv, false).unwrap();
    assert!(installed.contains("// mine") && installed.contains(user_hook));
    let doc = parse_jsonc(&installed);
    assert_eq!(doc["theme"], "dark");
    assert_eq!(doc["hooks"].as_array().unwrap().len(), 10);
    assert_eq!(doc["hooks"][1]["command"][0], argv[0].as_str());

    let removed = connor::connor_config(&broken, &argv, true).unwrap();
    assert!(removed.contains(user_hook) && !removed.contains(MARKER));
    assert_eq!(parse_jsonc(&removed)["hooks"].as_array().unwrap().len(), 1);
}

#[test]
fn connor_settings_broken_by_the_user_are_still_refused() {
    let broken = broken_windows_settings(r#"{ "event": "turn_end", "command": ["C:\mine"] }"#);
    let argv = vec![r"C:\hook.exe".to_owned(), MARKER.to_owned()];
    assert!(connor::connor_config(&broken, &argv, false).is_err());
}

#[test]
fn connor_hooks_refuse_a_non_array_hooks_value() {
    let argv = vec!["/tmp/hook".to_owned(), MARKER.to_owned()];
    assert!(
        connor::connor_config(r#"{"hooks": {}}"#, &argv, false)
            .unwrap_err()
            .to_string()
            .contains("array")
    );
    assert!(
        connor::connor_config("[]", &argv, false)
            .unwrap_err()
            .to_string()
            .contains("object")
    );
}

#[test]
fn connor_events_map_lifecycle_and_permission() {
    let event = |payload: Value| {
        normalize(NormalizeInput {
            kind: "connor",
            session: "s",
            parent: "p",
            payload: &payload,
        })
        .unwrap()
        .unwrap()
    };
    let base = json!({"threadId": "01a2c78d-17e0-77b2-a3a6-90457598a622"});
    let with = |value: Value| {
        let mut payload = base.clone();
        payload
            .as_object_mut()
            .unwrap()
            .extend(value.as_object().unwrap().clone());
        payload
    };
    let start = event(with(json!({"event": "session_start"})));
    assert_eq!(start.state, AgentState::Unknown);
    assert_eq!(
        start.provider_session_id.as_deref(),
        Some("01a2c78d-17e0-77b2-a3a6-90457598a622")
    );
    let resume = start.resume.unwrap();
    assert_eq!(resume.program, "connor");
    assert_eq!(
        resume.args,
        vec!["chat", "--resume", "01a2c78d-17e0-77b2-a3a6-90457598a622"]
    );
    assert_eq!(
        event(with(json!({"event": "user_prompt_submit", "prompt": "hi"}))).state,
        AgentState::Running
    );
    assert_eq!(
        event(with(
            json!({"event": "pre_tool", "tool": {"id": "t1", "name": "read_file", "input": {}}})
        ))
        .state,
        AgentState::Running
    );
    assert_eq!(
        event(with(
            json!({"event": "pre_tool", "tool": {"id": "t2", "name": "ask_user", "input": {}}})
        ))
        .state,
        AgentState::WaitingInput
    );
    assert_eq!(
        event(with(
            json!({"event": "post_tool", "tool": {"id": "t1", "name": "read_file"}})
        ))
        .state,
        AgentState::Running
    );
    assert_eq!(
        event(with(json!({"event": "pre_compact"}))).state,
        AgentState::Running
    );
    let done = event(with(json!({"event": "turn_end", "lastMessage": "all set"})));
    assert_eq!(done.state, AgentState::Completed);
    assert_eq!(done.summary, "all set");
    let permission = event(with(json!({
        "event": "permission_request",
        "tool": {"id": "t3", "name": "write_file", "input": {"path": "a.rs"}},
        "canAllow": true
    })));
    assert_eq!(permission.state, AgentState::WaitingPermission);
    assert!(matches!(
        permission.prompt,
        Some(terminator_core::remote_relay::PromptSignal::Open { .. })
    ));
    let question = event(with(json!({
        "event": "permission_request",
        "tool": {"id": "t4", "name": "ask_user", "input": {"question": "Which?"}}
    })));
    assert_eq!(question.state, AgentState::WaitingInput);
    assert!(question.prompt.is_none());
    let question_notice = event(with(json!({"event": "notification", "reason": "question"})));
    assert_eq!(question_notice.state, AgentState::WaitingInput);
    let permission_notice = event(with(
        json!({"event": "notification", "reason": "permission"}),
    ));
    assert_eq!(permission_notice.state, AgentState::WaitingPermission);
    assert_eq!(
        permission_notice.prompt,
        Some(terminator_core::remote_relay::PromptSignal::Reminder)
    );
    assert_eq!(
        event(with(json!({"event": "session_end"}))).state,
        AgentState::Stopped
    );
}

#[test]
fn new_agent_removal_without_config_creates_no_files() {
    for kind in ["gemini", "copilot", "droid", "qwen"] {
        let home = tempfile::tempdir().unwrap();
        let path = run(home.path(), kind, true);
        assert!(!path.exists(), "{kind} created {}", path.display());
    }
}

fn state(kind: &str, payload: Value) -> Option<AgentState> {
    normalize(NormalizeInput {
        kind,
        session: "s",
        parent: "p",
        payload: &payload,
    })
    .unwrap()
    .map(|event| event.state)
}

#[test]
fn gemini_turn_events_map_to_running_waiting_and_done() {
    let event = |name: &str| json!({"hook_event_name": name, "session_id": "g"});
    assert_eq!(
        state("gemini", event("BeforeAgent")),
        Some(AgentState::Running)
    );
    assert_eq!(
        state("gemini", event("AfterTool")),
        Some(AgentState::Running)
    );
    assert_eq!(
        state("gemini", event("AfterAgent")),
        Some(AgentState::Completed)
    );
    assert_eq!(
        state("gemini", event("SessionEnd")),
        Some(AgentState::Stopped)
    );
    let permission = json!({
        "hook_event_name": "Notification",
        "notification_type": "ToolPermission",
        "session_id": "g",
        "message": "Allow shell?"
    });
    assert_eq!(
        state("gemini", permission),
        Some(AgentState::WaitingPermission)
    );
}

#[test]
fn copilot_notification_payloads_map_permission_and_questions() {
    let permission = json!({
        "sessionId": "c",
        "hook_event_name": "Notification",
        "notification_type": "permission_prompt",
        "message": "Permission needed",
        "title": "Permission needed"
    });
    assert_eq!(
        state("copilot", permission.clone()),
        Some(AgentState::WaitingPermission)
    );
    let event = normalize(NormalizeInput {
        kind: "copilot",
        session: "s",
        parent: "p",
        payload: &permission,
    })
    .unwrap()
    .unwrap();
    assert_eq!(
        event.prompt,
        Some(terminator_core::remote_relay::PromptSignal::Reminder)
    );
    assert_eq!(event.provider_session_id.as_deref(), Some("c"));
    let question = json!({
        "sessionId": "c",
        "hook_event_name": "Notification",
        "notification_type": "elicitation_dialog",
        "message": "Which option?"
    });
    assert_eq!(
        state("copilot", question.clone()),
        Some(AgentState::WaitingInput)
    );
    // Background-agent notifications do not drive the parent session.
    for kind in ["agent_completed", "agent_idle", "shell_completed"] {
        let payload = json!({
            "sessionId": "c",
            "hook_event_name": "Notification",
            "notification_type": kind
        });
        assert_eq!(state("copilot", payload), None, "{kind}");
    }
}

#[test]
fn claude_style_agents_map_permission_and_stop() {
    for kind in ["droid", "qwen"] {
        let notification = json!({
            "hook_event_name": "Notification",
            "notification_type": "permission_prompt",
            "session_id": "d"
        });
        assert_eq!(
            state(kind, notification),
            Some(AgentState::WaitingPermission)
        );
        let stop = json!({"hook_event_name": "Stop", "session_id": "d"});
        assert_eq!(state(kind, stop), Some(AgentState::Completed));
    }
    let copilot = json!({"hook_event_name": "UserPromptSubmit", "session_id": "c"});
    assert_eq!(state("copilot", copilot), Some(AgentState::Running));
}
