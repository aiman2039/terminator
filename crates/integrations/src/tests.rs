use super::*;
#[test]
fn installers_preserve_unrelated_hooks_and_are_idempotent() {
    for kind in ["claude", "grok", "muse"] {
        let home = tempfile::tempdir().unwrap();
        let path = config_path(home.path(), kind).unwrap();
        atomic_write(&path,br#"{"theme":"dark","hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo mine"}]}]}}"#).unwrap();
        let helper = Path::new("/tmp/space dir/hook");
        install(InstallInput {
            home: home.path(),
            kind,
            helper,
            remove: false,
        })
        .unwrap();
        let once = fs::read_to_string(&path).unwrap();
        install(InstallInput {
            home: home.path(),
            kind,
            helper,
            remove: false,
        })
        .unwrap();
        assert_eq!(once, fs::read_to_string(&path).unwrap());
        install(InstallInput {
            home: home.path(),
            kind,
            helper,
            remove: true,
        })
        .unwrap();
        let after = fs::read_to_string(path).unwrap();
        assert!(after.contains("echo mine"));
        assert!(!after.contains(MARKER));
    }
}
#[test]
fn remove_without_config_creates_no_files() {
    for kind in [
        "claude", "grok", "muse", "codex", "cursor", "opencode", "connor",
    ] {
        let home = tempfile::tempdir().unwrap();
        let path = install(InstallInput {
            home: home.path(),
            kind,
            helper: Path::new("/tmp/hook"),
            remove: true,
        })
        .unwrap();
        assert!(!path.exists(), "{kind} created {}", path.display());
        assert!(!muse_settings_path(home.path()).exists());
    }
}
#[test]
fn update_installed_repairs_configured_hooks_only_when_content_changes() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::at(home.path().join("data"));
    let helper = home.path().join("terminator-hook");
    fs::write(&helper, "#!/bin/sh\n").unwrap();
    for kind in ["claude", "opencode", "muse"] {
        install_at(InstallAtInput {
            home: home.path(),
            kind,
            helper: &helper,
            remove: false,
            paths: &paths,
        })
        .unwrap();
    }
    // Simulate hooks from an older build with the same helper and paths.
    let claude = config_path(home.path(), "claude").unwrap();
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(&claude).unwrap()).unwrap();
    let hooks = doc["hooks"].as_object_mut().unwrap();
    assert!(hooks.len() > 1);
    let removed_claude = hooks.keys().next().cloned().unwrap();
    hooks.remove(&removed_claude);
    fs::write(&claude, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    let opencode = config_path(home.path(), "opencode").unwrap();
    fs::write(
        &opencode,
        format!(
            "// {MARKER}\nconst helper = {};\n",
            json!(helper.to_string_lossy())
        ),
    )
    .unwrap();
    let muse = config_path(home.path(), "muse").unwrap();
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(&muse).unwrap()).unwrap();
    let hooks = doc["hooks"].as_object_mut().unwrap();
    let removed_muse = hooks.keys().next().cloned().unwrap();
    hooks.remove(&removed_muse);
    fs::write(&muse, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();

    let updated = update_installed(home.path(), &helper, &paths);
    assert!(updated.kinds.contains(&"claude"), "{:?}", updated.kinds);
    assert!(updated.kinds.contains(&"opencode"));
    assert!(updated.kinds.contains(&"muse"));
    assert_eq!(updated.errors.len(), 0, "{:?}", updated.errors);
    let doc: Value = serde_json::from_str(&fs::read_to_string(&claude).unwrap()).unwrap();
    assert!(
        doc["hooks"]
            .as_object()
            .unwrap()
            .contains_key(&removed_claude)
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(&muse).unwrap()).unwrap();
    assert!(
        doc["hooks"]
            .as_object()
            .unwrap()
            .contains_key(&removed_muse)
    );
    assert!(
        fs::read_to_string(&opencode)
            .unwrap()
            .contains("async setup(ctx)")
    );
    assert!(!config_path(home.path(), "codex").unwrap().exists());
    let again = update_installed(home.path(), &helper, &paths);
    assert_eq!(again.kinds.len(), 0, "{:?}", again.kinds);
    assert_eq!(again.errors.len(), 0, "{:?}", again.errors);

    // Another installation path or a missing helper leaves hooks alone.
    let other = tempfile::tempdir().unwrap();
    let other_helper = other.path().join("terminator-hook");
    fs::write(&other_helper, "#!/bin/sh\n").unwrap();
    let moved = install_at(InstallAtInput {
        home: other.path(),
        kind: "claude",
        helper: Path::new("/tmp/different-install/terminator-hook"),
        remove: false,
        paths: &paths,
    })
    .unwrap();
    let before = fs::read_to_string(&moved).unwrap();
    let skipped = update_installed(other.path(), &other_helper, &paths);
    assert_eq!(skipped.kinds.len(), 0, "{:?}", skipped.kinds);
    assert_eq!(fs::read_to_string(&moved).unwrap(), before);
    let missing = update_installed(home.path(), &home.path().join("missing"), &paths);
    assert_eq!(missing.kinds.len(), 0);
    assert!(
        missing
            .errors
            .iter()
            .any(|error| error.contains("helper not found"))
    );
}

#[test]
fn backups_within_one_second_do_not_overwrite_each_other() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("settings.json");
    let first = backup_path(&path);
    fs::write(&first, "original").unwrap();
    let second = backup_path(&path);
    assert_ne!(first, second);
    assert_eq!(fs::read_to_string(first).unwrap(), "original");
}
#[cfg(unix)]
#[test]
fn rewriting_a_config_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("settings.json");
    fs::write(&path, "{}").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    write_config(&path, b"{\"a\":1}").unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"a\":1}");
}
#[test]
fn codex_preserves_comments_and_hooks() {
    let source = "# user comment\nmodel = \"example\"\n[[hooks.Stop]]\nhooks = [{type=\"command\", command=\"echo user\"}]\n";
    let once = codex_config(source, &format!("/tmp/hook # {MARKER}"), false).unwrap();
    let twice = codex_config(&once, &format!("/tmp/hook # {MARKER}"), false).unwrap();
    assert_eq!(once, twice);
    let clean = codex_config(&twice, "", true).unwrap();
    assert!(clean.contains("# user comment"));
    assert!(clean.contains("echo user"));
    assert!(!clean.contains(MARKER));
}
#[test]
fn anonymous_and_unrelated_events_not_guessed() {
    assert!(
        normalize(NormalizeInput {
            kind: "claude",
            session: "s",
            parent: "p",
            payload: &json!({"hook_event_name":"Stop"})
        })
        .unwrap()
        .is_none()
    );
    assert!(normalize(NormalizeInput { kind: "claude", session: "s", parent: "p", payload: &json!({"hook_event_name":"Notification","notification_type":"auth_success","session_id":"a"}) }).unwrap().is_none());
}
#[test]
fn permission_and_resume_mapping() {
    let e = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name":"PermissionRequest","session_id":"a"}),
    })
    .unwrap()
    .unwrap();
    assert_eq!(e.state, AgentState::WaitingPermission);
    assert_eq!(e.resume.unwrap().args, vec!["--resume", "a"]);
}
fn prompt_of(
    payload: Value,
) -> (
    AgentState,
    Option<terminator_core::remote_relay::PromptSignal>,
) {
    let e = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &payload,
    })
    .unwrap()
    .unwrap();
    (e.state, e.prompt)
}
#[test]
fn permission_prompts_open_close_and_clear_from_hook_input_only() {
    use terminator_core::remote_relay::{PromptSignal, prompt};
    let input = json!({"command": "rm -rf build\n", "description": "clean"});
    let key = prompt::tool_key("Bash", &input);
    let (state, open) = prompt_of(
        json!({"hook_event_name":"PermissionRequest","session_id":"a","tool_name":"Bash","tool_input":input}),
    );
    assert_eq!(state, AgentState::WaitingPermission);
    assert_eq!(
        open,
        Some(PromptSignal::Open {
            key: key.clone(),
            tool: "Bash".into(),
            summary: "rm -rf build".into(),
            truncated: Some(false),
            complete: true,
            details: prompt::tool_details("Bash", &input, None),
        })
    );
    for name in ["PostToolUse", "PostToolUseFailure"] {
        let (state, close) = prompt_of(
            json!({"hook_event_name":name,"session_id":"a","tool_name":"Bash","tool_input":input,"tool_use_id":"t1"}),
        );
        assert_eq!(state, AgentState::Running, "{name}");
        assert_eq!(close, Some(PromptSignal::Close { key: key.clone() }));
    }
    // The late permission notification is only a reminder.
    let (_, late) = prompt_of(
        json!({"hook_event_name":"Notification","notification_type":"permission_prompt","session_id":"a"}),
    );
    assert_eq!(late, Some(PromptSignal::Reminder));
    for name in [
        "Stop",
        "UserPromptSubmit",
        "Interrupt",
        "SessionEnd",
        "StopFailure",
    ] {
        let (_, clear) = prompt_of(json!({"hook_event_name":name,"session_id":"a"}));
        assert_eq!(clear, Some(PromptSignal::ClearAll), "{name}");
    }
    let (_, pre) = prompt_of(
        json!({"hook_event_name":"PreToolUse","session_id":"a","tool_name":"Read","tool_input":{}}),
    );
    assert_eq!(pre, None);
}
#[test]
fn claude_installs_post_tool_use_failure() {
    let home = tempfile::tempdir().unwrap();
    let path = install(InstallInput {
        home: home.path(),
        kind: "claude",
        helper: Path::new("/tmp/hook"),
        remove: false,
    })
    .unwrap();
    let config = fs::read_to_string(path).unwrap();
    assert!(config.contains("\"PostToolUseFailure\""));
    // Without SubagentStop a child seen through its tool events never ends.
    assert!(config.contains("\"SubagentStart\""));
    assert!(config.contains("\"SubagentStop\""));
}
#[test]
fn claude_subagent_stop_and_tool_events_name_the_same_child() {
    let event = |payload: Value| {
        normalize(NormalizeInput {
            kind: "claude",
            session: "s",
            parent: "p",
            payload: &payload,
        })
        .unwrap()
        .unwrap()
    };
    // Documented SubagentStop input (background `run_in_background` agents too).
    let stop = event(json!({
        "hook_event_name": "SubagentStop",
        "session_id": "a",
        "stop_hook_active": false,
        "agent_id": "a72f6e4efe867a663",
        "agent_type": "general-purpose",
        "agent_transcript_path": "/tmp/t/subagents/agent-a72f6e4efe867a663.jsonl",
        "last_assistant_message": "done"
    }));
    let tool = event(json!({
        "hook_event_name": "PostToolUse",
        "session_id": "a",
        "agent_id": "a72f6e4efe867a663",
        "agent_type": "general-purpose",
        "tool_name": "Read",
        "tool_input": {},
        "tool_use_id": "t1"
    }));
    let start = event(json!({
        "hook_event_name": "SubagentStart",
        "session_id": "a",
        "agent_id": "a72f6e4efe867a663",
        "agent_type": "general-purpose"
    }));
    assert_eq!(stop.state, AgentState::Completed);
    assert_eq!(tool.state, AgentState::Running);
    assert_eq!(
        stop.effective_invocation_id(),
        tool.effective_invocation_id()
    );
    assert_eq!(
        stop.effective_invocation_id(),
        start.effective_invocation_id()
    );
    assert!(start.subagent_start);
    assert!(!tool.subagent_start && !stop.subagent_start);
}
#[test]
fn hook_model_and_permission_mode_become_usage_without_changing_state() {
    let e = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "SessionStart",
            "session_id": "a",
            "model": "claude-opus",
            "permission_mode": "plan"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(e.state, AgentState::Unknown);
    let usage = e.usage.unwrap();
    assert_eq!(usage.model.as_deref(), Some("claude-opus"));
    assert_eq!(usage.permission_mode.as_deref(), Some("plan"));
    let plain = normalize(NormalizeInput {
        kind: "gemini",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name":"AfterAgent","session_id":"a"}),
    })
    .unwrap()
    .unwrap();
    assert!(plain.usage.is_none());
}
#[test]
fn a_usage_event_names_the_same_agent_run_as_its_hooks() {
    use terminator_core::agent_workflow::AgentUsage;
    let payload = json!({"session_id": "a", "model": {"id": "claude-opus"}});
    let hook = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name": "SessionStart", "session_id": "a"}),
    })
    .unwrap()
    .unwrap();
    let input = || NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &payload,
    };
    let event = usage_event(input(), AgentUsage::new(Some("claude-opus"), None)).unwrap();
    assert_eq!(event.agent_invocation_id, hook.agent_invocation_id);
    assert_eq!(event.terminal_session_id, "s");
    assert_eq!(event.request_id, None);
    assert!(event.summary.is_empty() && event.details.is_empty() && event.resume.is_none());
    assert_eq!(event.usage.unwrap().model.as_deref(), Some("claude-opus"));
    assert!(usage_event(input(), None).is_none());
    let no_session = json!({"model": {"id": "m"}});
    assert!(
        usage_event(
            NormalizeInput {
                kind: "claude",
                session: "s",
                parent: "p",
                payload: &no_session,
            },
            AgentUsage::new(Some("m"), None),
        )
        .is_none()
    );
}
#[test]
fn newer_agents_get_their_documented_resume_commands() {
    for (kind, program, args) in [
        ("gemini", "gemini", vec!["--resume", "a"]),
        ("copilot", "copilot", vec!["--resume=a"]),
        ("droid", "droid", vec!["--resume", "a"]),
        ("qwen", "qwen", vec!["--resume", "a"]),
        ("connor", "connor", vec!["chat", "--resume", "a"]),
    ] {
        let e = normalize(NormalizeInput {
            kind,
            session: "s",
            parent: "p",
            payload: &json!({"hook_event_name":"SessionStart","session_id":"a"}),
        })
        .unwrap()
        .unwrap();
        let resume = e.resume.unwrap();
        assert_eq!(resume.program, program, "{kind}");
        assert_eq!(resume.args, args, "{kind}");
    }
}
#[test]
fn grok_camel_case_permission_notification() {
    let e = normalize(NormalizeInput {
        kind: "grok",
        session: "s",
        parent: "p",
        payload: &json!({
            "hookEventName": "notification",
            "sessionId": "abc",
            "notificationType": "permission_prompt"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(e.state, AgentState::WaitingPermission);
    assert_eq!(e.provider_session_id.as_deref(), Some("abc"));
}
#[test]
fn codex_installs_notification_hooks() {
    let config = codex_config("", "/tmp/hook # terminator-managed:v1", false).unwrap();
    assert!(config.contains("[[hooks.Notification]]"));
    assert!(config.contains("[[hooks.PermissionRequest]]"));
}
#[test]
fn opencode_plugin_forwards_permission_and_question_events() {
    let home = tempfile::tempdir().unwrap();
    let helper = Path::new("/tmp/space dir/hook");
    let path = install(InstallInput {
        home: home.path(),
        kind: "opencode",
        helper,
        remove: false,
    })
    .unwrap();
    let once = fs::read_to_string(&path).unwrap();
    assert!(once.contains(MARKER));
    assert!(once.contains("permission.v2.asked"));
    assert!(once.contains("question.v2.asked"));
    assert!(once.contains("question.rejected"));
    assert!(once.contains("export default"));
    assert!(once.contains("async setup(ctx)"));
    assert!(once.contains("async function server"));
    assert!(once.contains("terminator-opencode-"));
    assert!(once.contains("terminator_event: randomUUID()"));
    assert!(once.contains("/tmp/space dir/hook"));
    install(InstallInput {
        home: home.path(),
        kind: "opencode",
        helper,
        remove: false,
    })
    .unwrap();
    assert_eq!(once, fs::read_to_string(&path).unwrap());
    install(InstallInput {
        home: home.path(),
        kind: "opencode",
        helper,
        remove: true,
    })
    .unwrap();
    assert!(!path.exists());
}
#[test]
fn opencode_permission_and_question_map_like_notifications() {
    let perm = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "permission.asked",
            "properties": { "id": "req-1", "sessionID": "oc-1" }
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(perm.state, AgentState::WaitingPermission);
    assert_eq!(perm.provider_session_id.as_deref(), Some("oc-1"));
    assert_eq!(perm.request_id.as_deref(), Some("req-1"));
    assert_eq!(perm.resume.unwrap().args, vec!["--session", "oc-1"]);

    let perm_v2 = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "permission.v2.asked",
            "data": { "id": "req-2", "sessionID": "oc-2" }
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(perm_v2.state, AgentState::WaitingPermission);
    assert_eq!(perm_v2.provider_session_id.as_deref(), Some("oc-2"));
    assert_eq!(perm_v2.request_id.as_deref(), Some("req-2"));

    let question = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "question.asked",
            "properties": { "id": "q-1", "sessionID": "oc-1" }
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(question.state, AgentState::WaitingInput);

    let question_v2 = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "question.v2.asked",
            "data": { "id": "q-2", "sessionID": "oc-2" }
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(question_v2.state, AgentState::WaitingInput);

    let replied = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "question.v2.replied",
            "data": { "requestID": "q-2", "sessionID": "oc-2" }
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(replied.state, AgentState::Running);

    let rejected = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "question.rejected",
            "properties": { "requestID": "q-1", "sessionID": "oc-1" }
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(rejected.state, AgentState::Running);
}
#[test]
fn muse_settings_keep_user_keys_and_subagent_hooks() {
    let home = tempfile::tempdir().unwrap();
    let settings = home.path().join(".config/muse/settings.json");
    atomic_write(
        &settings,
        br#"{"schema_version":1,"model":"muse-spark","hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo mine"}]}]}}"#,
    )
    .unwrap();
    let helper = Path::new("/tmp/space dir/hook");
    install(InstallInput {
        home: home.path(),
        kind: "muse",
        helper,
        remove: false,
    })
    .unwrap();
    let once = fs::read_to_string(&settings).unwrap();
    assert!(once.contains(MARKER));
    assert!(once.contains("SubagentStop"));
    assert!(once.contains("echo mine"));
    assert!(once.contains("muse-spark"));
    assert!(
        fs::read_to_string(config_path(home.path(), "muse").unwrap())
            .unwrap()
            .contains("SubagentStop")
    );
    install(InstallInput {
        home: home.path(),
        kind: "muse",
        helper,
        remove: false,
    })
    .unwrap();
    assert_eq!(once, fs::read_to_string(&settings).unwrap());
    assert!(installed(home.path(), "muse"));
    install(InstallInput {
        home: home.path(),
        kind: "muse",
        helper,
        remove: true,
    })
    .unwrap();
    let after = fs::read_to_string(&settings).unwrap();
    assert!(after.contains("echo mine"));
    assert!(after.contains("muse-spark"));
    assert!(!after.contains(MARKER));
    assert!(!installed(home.path(), "muse"));
}
#[test]
fn muse_subagent_stop_completes() {
    let event = normalize(NormalizeInput {
        kind: "muse",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name":"SubagentStop","session_id":"child"}),
    })
    .unwrap()
    .unwrap();
    assert_eq!(event.state, AgentState::Completed);
    assert_eq!(event.provider_session_id.as_deref(), Some("child"));
}
#[test]
fn opencode_unknown_events_ignored() {
    assert!(
        normalize(NormalizeInput {
            kind: "opencode",
            session: "s",
            parent: "p",
            payload: &json!({"type":"file.edited","properties":{"sessionID":"x"}})
        })
        .unwrap()
        .is_none()
    );
}
#[test]
fn cursor_hooks_keep_user_commands_and_skip_permission_events() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), "cursor").unwrap();
    atomic_write(
        &path,
        br#"{"version":1,"extra":true,"hooks":{"stop":[{"command":"echo mine"}],"beforeShellExecution":[{"command":"echo gate"}]}}"#,
    )
    .unwrap();
    let helper = Path::new("/tmp/space dir/hook");
    install(InstallInput {
        home: home.path(),
        kind: "cursor",
        helper,
        remove: false,
    })
    .unwrap();
    let once = fs::read_to_string(&path).unwrap();
    install(InstallInput {
        home: home.path(),
        kind: "cursor",
        helper,
        remove: false,
    })
    .unwrap();
    assert_eq!(once, fs::read_to_string(&path).unwrap());
    let doc: Value = serde_json::from_str(&once).unwrap();
    assert_eq!(doc["version"].as_u64(), Some(1));
    assert_eq!(doc["extra"].as_bool(), Some(true));
    let hooks = doc["hooks"].as_object().unwrap();
    for event in [
        "sessionStart",
        "beforeSubmitPrompt",
        "postToolUse",
        "postToolUseFailure",
        "afterAgentResponse",
        "stop",
        "sessionEnd",
    ] {
        assert!(
            hooks[event]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["command"].as_str().unwrap_or("").contains(MARKER)),
            "{event}"
        );
    }
    assert!(
        hooks["stop"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["command"] == "echo mine")
    );
    assert_eq!(hooks["beforeShellExecution"][0]["command"], "echo gate");
    assert!(!hooks.contains_key("preToolUse"));
    assert!(!hooks.contains_key("beforeReadFile"));
    assert!(!hooks.contains_key("subagentStart"));
    let prompt = hooks["beforeSubmitPrompt"][0]["command"].as_str().unwrap();
    assert!(prompt.contains("{\"continue\":true}"));
    assert!(prompt.contains("/tmp/space dir/hook"));
    assert_eq!(hooks["sessionStart"][0]["timeout"].as_u64(), Some(2));
    let observe = hooks["stop"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["command"].as_str().unwrap_or("").contains(MARKER))
        .unwrap()["command"]
        .as_str()
        .unwrap();
    assert!(observe.contains("printf '%s\\n' '{}'"));
    install(InstallInput {
        home: home.path(),
        kind: "cursor",
        helper,
        remove: true,
    })
    .unwrap();
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.contains("echo mine"));
    assert!(after.contains("echo gate"));
    assert!(after.contains("\"extra\": true"));
    assert!(!after.contains(MARKER));
    assert!(!installed(home.path(), "cursor"));
}
#[test]
fn cursor_rejects_unknown_schema_and_nested_groups() {
    let home = tempfile::tempdir().unwrap();
    let path = config_path(home.path(), "cursor").unwrap();
    let versioned = "{\"version\":2,\"hooks\":{}}\n";
    atomic_write(&path, versioned.as_bytes()).unwrap();
    let helper = Path::new("/tmp/hook");
    assert!(
        install(InstallInput {
            home: home.path(),
            kind: "cursor",
            helper,
            remove: false
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), versioned);
    atomic_write(
        &path,
        br#"{"version":1,"hooks":{"stop":[{"hooks":[{"type":"command","command":"echo mine"}]}]}}"#,
    )
    .unwrap();
    let before = fs::read_to_string(&path).unwrap();
    assert!(
        install(InstallInput {
            home: home.path(),
            kind: "cursor",
            helper,
            remove: false
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
}
#[test]
fn cursor_cli_session_end_reports_the_real_outcome_without_a_stop_hook() {
    // Sanitized payload from the real Cursor CLI Reply OK check.
    let payload: Value = serde_json::from_str(include_str!(
        "../tests/fixtures/cursor-session-end-completed.json"
    ))
    .unwrap();
    let completed = normalize(NormalizeInput {
        kind: "cursor",
        session: "s",
        parent: "p",
        payload: &payload,
    })
    .unwrap()
    .unwrap();
    assert_eq!(completed.state, AgentState::Completed);
    assert_eq!(completed.summary, "Completed");
    assert!(completed.state.actionable());
    for (reason, expected) in [
        ("error", AgentState::Failed),
        ("aborted", AgentState::Unknown),
        ("window_close", AgentState::Stopped),
        ("user_close", AgentState::Stopped),
        ("unrecognized", AgentState::Stopped),
    ] {
        let mut ended = payload.clone();
        ended["reason"] = json!(reason);
        // A stale final_status must not turn a user-close into completion.
        assert_eq!(
            normalize(NormalizeInput {
                kind: "cursor",
                session: "s",
                parent: "p",
                payload: &ended
            })
            .unwrap()
            .unwrap()
            .state,
            expected
        );
    }
    assert_eq!(
        normalize(NormalizeInput {
            kind: "claude",
            session: "s",
            parent: "p",
            payload: &payload
        })
        .unwrap()
        .unwrap()
        .state,
        AgentState::Stopped
    );
}

#[test]
fn cursor_events_map_conversation_without_prompt_text() {
    let completed = normalize(NormalizeInput {
        kind: "cursor",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "stop",
            "conversation_id": "chat-1",
            "status": "completed"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(completed.state, AgentState::Completed);
    assert_eq!(completed.provider_session_id.as_deref(), Some("chat-1"));
    let resume = completed.resume.unwrap();
    assert_eq!(resume.program, "cursor-agent");
    assert_eq!(resume.args, vec!["--resume", "chat-1"]);
    let failed = normalize(NormalizeInput {
        kind: "cursor",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name":"stop","conversation_id":"chat-1","status":"error"}),
    })
    .unwrap()
    .unwrap();
    assert_eq!(failed.state, AgentState::Failed);
    let aborted = normalize(NormalizeInput {
        kind: "cursor",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name":"stop","conversation_id":"chat-1","status":"aborted"}),
    })
    .unwrap()
    .unwrap();
    assert_eq!(aborted.state, AgentState::Unknown);
    let prompt = normalize(NormalizeInput {
        kind: "cursor",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "beforeSubmitPrompt",
            "conversation_id": "chat-1",
            "prompt": "secret token"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(prompt.state, AgentState::Running);
    assert_eq!(prompt.summary, "Working");
    assert!(!prompt.details.contains("secret"));
    let ended = normalize(NormalizeInput { kind: "cursor", session: "s", parent: "p", payload: &json!({"hook_event_name":"sessionEnd","session_id":"chat-1","reason":"user_close"}) })
    .unwrap()
    .unwrap();
    assert_eq!(ended.state, AgentState::Stopped);
    assert!(
        normalize(NormalizeInput {
            kind: "cursor",
            session: "s",
            parent: "p",
            payload: &json!({"hook_event_name":"workspaceOpen","cursor_version":"1.0"})
        })
        .unwrap()
        .is_none()
    );
}

#[test]
fn truncated_permission_summary_sets_the_flag_and_bidi_is_stripped() {
    use terminator_core::remote_relay::PromptSignal;
    let long = format!("rm\u{202e} -rf {}", "x".repeat(500));
    let (_, prompt) = prompt_of(json!({
        "hook_event_name": "PermissionRequest",
        "session_id": "a",
        "tool_name": "Ba\u{2066}sh",
        "tool_input": {"command": long}
    }));
    let Some(PromptSignal::Open {
        tool,
        summary,
        truncated,
        ..
    }) = prompt
    else {
        panic!("expected open prompt");
    };
    assert_eq!(tool, "Bash");
    assert!(!summary.contains('\u{202e}'));
    assert_eq!(
        summary.chars().count(),
        terminator_core::remote_relay::prompt::MAX_SUMMARY
    );
    assert_eq!(truncated, Some(true));
}

/// `(summary, permits Allow)` of a permission hook; both flags must agree.
fn permission_of(tool: &str, input: &Value, cwd: Option<&str>) -> (String, bool) {
    use terminator_core::remote_relay::PromptSignal;
    let mut payload = json!({"hook_event_name": "PermissionRequest", "session_id": "a",
        "tool_name": tool, "tool_input": input});
    if let Some(cwd) = cwd {
        payload["cwd"] = json!(cwd);
    }
    let (
        _,
        Some(PromptSignal::Open {
            summary,
            truncated,
            complete,
            ..
        }),
    ) = prompt_of(payload)
    else {
        panic!("expected open prompt");
    };
    assert_eq!(truncated, Some(!complete));
    (summary, complete)
}

#[test]
fn a_hidden_input_field_permits_no_phone_allow() {
    let hidden = json!({"path": "/a", "body": "x".repeat(300)});
    assert_eq!(
        permission_of("mcp__github__create_file", &hidden, None),
        ("/a".to_owned(), false)
    );
    let risky = json!({"command": "ls", "workdir": "/etc"});
    assert_eq!(
        permission_of("Bash", &risky, None),
        ("ls".to_owned(), false)
    );
    let long_name = format!("mcp__{}", "x".repeat(80));
    assert!(!permission_of(&long_name, &json!({}), None).1);
}

#[test]
fn a_command_in_another_folder_shows_that_folder() {
    let own = std::env::current_dir().unwrap();
    let input = json!({"command": "ls", "description": "List", "timeout": 5});
    assert_eq!(
        permission_of("Bash", &input, own.to_str()),
        ("ls".to_owned(), true)
    );
    assert_eq!(
        permission_of("Bash", &input, Some("/no/such/folder")),
        (r#"ls [cwd: "/no/such/folder"]"#.to_owned(), true)
    );
}

#[test]
fn claude_idle_prompt_is_an_idle_reminder_not_waiting_input() {
    let event = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "Notification",
            "notification_type": "idle_prompt",
            "session_id": "a"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(event.state, AgentState::Completed);
    assert!(event.idle_reminder);
    assert_eq!(event.prompt, None);
    let dialog = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "Notification",
            "notification_type": "elicitation_dialog",
            "session_id": "a"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(dialog.state, AgentState::WaitingInput);
    assert!(!dialog.idle_reminder);
}

#[test]
fn claude_subagent_events_get_their_own_child_invocation() {
    let parent = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({"hook_event_name": "UserPromptSubmit", "session_id": "a"}),
    })
    .unwrap()
    .unwrap();
    let child = normalize(NormalizeInput {
        kind: "claude",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "SubagentStart",
            "session_id": "a",
            "agent_id": "agent-1",
            "agent_type": "Explore"
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(child.state, AgentState::Running);
    assert_eq!(child.agent_invocation_id, parent.agent_invocation_id);
    assert_eq!(
        child.parent_invocation_id.as_deref(),
        Some(parent.agent_invocation_id.as_str())
    );
    assert_eq!(child.subagent_id.as_deref(), Some("agent-1"));
    assert!(child.effective_invocation_id().ends_with(":sub:agent-1"));
    assert_eq!(child.subagent_name.as_deref(), Some("Explore"));
    assert!(
        child.resume.is_none(),
        "child records carry no resume command"
    );
}

fn normalized_state(kind: &str, payload: Value) -> Option<AgentState> {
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
fn opencode_question_cancellation_and_failure_follow_recorded_events() {
    for event in ["question.rejected", "question.v2.rejected"] {
        assert_eq!(
            normalized_state(
                "opencode",
                json!({"type": event, "properties": {"sessionID": "x"}})
            ),
            Some(AgentState::Running),
            "{event}"
        );
    }
    assert_eq!(
        normalized_state(
            "opencode",
            json!({"type": "session.error", "properties": {"sessionID": "x"}})
        ),
        Some(AgentState::Failed)
    );
    assert_eq!(
        normalized_state(
            "opencode",
            json!({"type": "session.idle", "properties": {"sessionID": "x"}})
        ),
        Some(AgentState::Completed)
    );
}

#[test]
fn opencode_v2_execution_and_form_events_map_and_cancel_cleanly() {
    use terminator_core::remote_relay::PromptSignal;
    let cases = [
        ("session.execution.started", AgentState::Running),
        ("session.execution.succeeded", AgentState::Completed),
        ("session.execution.failed", AgentState::Failed),
        ("session.execution.interrupted", AgentState::Unknown),
        ("form.created", AgentState::WaitingInput),
        ("form.replied", AgentState::Running),
        ("form.cancelled", AgentState::Running),
        ("question.v2.cancelled", AgentState::Running),
    ];
    for (name, expected) in cases {
        assert_eq!(
            normalized_state(
                "opencode",
                json!({"type": name, "properties": {"sessionID": "x"}})
            ),
            Some(expected),
            "{name}"
        );
    }
    let interrupted = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({"type": "session.execution.interrupted", "properties": {"sessionID": "x"}}),
    })
    .unwrap()
    .unwrap();
    assert_eq!(interrupted.prompt, Some(PromptSignal::ClearAll));
    let failed = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({"type": "session.execution.failed", "properties": {"sessionID": "x"}}),
    })
    .unwrap()
    .unwrap();
    assert_eq!(failed.state, AgentState::Failed);
}

#[test]
fn opencode_form_payloads_read_nested_session_and_form_id() {
    let created = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "form.created",
            "data": {"form": {"id": "form-1", "sessionID": "oc-session"}}
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(created.state, AgentState::WaitingInput);
    assert_eq!(created.provider_session_id.as_deref(), Some("oc-session"));
    assert_eq!(created.request_id.as_deref(), Some("form-1"));
    assert!(!created.question_resolved);
    let cancelled = normalize(NormalizeInput {
        kind: "opencode",
        session: "s",
        parent: "p",
        payload: &json!({
            "type": "form.cancelled",
            "data": {"form": {"id": "form-1", "sessionID": "oc-session"}}
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(cancelled.state, AgentState::Running);
    assert!(cancelled.question_resolved);
    let codex = normalize(NormalizeInput {
        kind: "codex",
        session: "s",
        parent: "p",
        payload: &json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "codex-session",
            "turn_id": "turn-7",
            "tool_name": "Bash",
            "tool_input": {"command": "ls"}
        }),
    })
    .unwrap()
    .unwrap();
    assert_eq!(codex.turn_id.as_deref(), Some("turn-7"));
    assert_eq!(codex.request_id, None);
}
