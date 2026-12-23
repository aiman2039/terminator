use super::*;
use serde_json::json;

#[test]
fn equal_tool_calls_have_equal_keys_and_others_differ() {
    let a = tool_key("Bash", &json!({"command": "ls"}));
    assert_eq!(a, tool_key("Bash", &json!({"command": "ls"})));
    assert_ne!(a, tool_key("Bash", &json!({"command": "rm -rf x"})));
    assert_ne!(a, tool_key("Read", &json!({"command": "ls"})));
    assert_eq!(a.len(), KEY_LEN);
}

fn check(tool: &str, input: &Value, summary: &str, complete: bool) {
    assert_eq!(
        tool_summary(tool, input, None),
        (summary.to_owned(), complete),
        "{tool} {input}"
    );
}

#[test]
fn a_normal_shell_prompt_is_complete_without_its_harmless_fields() {
    let input = json!({"command": "cargo test\n", "description": "Run", "timeout": 9});
    check("Bash", &input, "cargo test", true);
    check("PowerShell", &input, "cargo test", true);
    let off = json!({"command": "ls", "run_in_background": false});
    check("Bash", &off, "ls", true);
    // A line break starts a second command: it stays visible.
    let two = json!({"command": "ls\nrm -rf x"});
    check("Bash", &two, "ls ⏎ rm -rf x", true);
}

#[test]
fn a_risky_shell_field_is_shown_or_the_summary_is_not_complete() {
    for (field, value, shown) in [
        ("run_in_background", json!(true), "true"),
        ("dangerouslyDisableSandbox", json!(true), "true"),
        (
            "sandbox_permissions",
            json!("require_escalated"),
            "\"require_escalated\"",
        ),
    ] {
        let mut input = json!({"command": "ls"});
        input[field] = value.clone();
        check("Bash", &input, &format!("ls [{field}: {shown}]"), true);
        // No space is left to show it.
        let long = "x".repeat(MAX_SUMMARY);
        let mut input = json!({"command": long});
        input[field] = value;
        check("Bash", &input, &long, false);
    }
    for field in ["cwd", "workdir", "env", "a_new_field"] {
        let mut input = json!({"command": "ls"});
        input[field] = json!("/etc");
        check("Bash", &input, "ls", false);
    }
    let network = json!({"command": "make", "description": "network-access https://a.b"});
    let shown = r#"make [description: "network-access https://a.b"]"#;
    check("Bash", &network, shown, true);
    assert_eq!(
        tool_summary("Bash", &json!({"command": "make"}), Some("/other")),
        (r#"make [cwd: "/other"]"#.to_owned(), true)
    );
}

fn details(tool: &str, input: &Value) -> Vec<(String, String)> {
    tool_details(tool, input, None)
        .into_iter()
        .map(|field| (field.name, field.value))
        .collect()
}

#[test]
fn details_hold_the_exact_text_of_a_long_edit() {
    let old = "\tlet a = 1;\n".repeat(80);
    let new = "\tlet a = \"2\";\n".repeat(80);
    let edit =
        json!({"file_path": "/a.rs", "old_string": old, "new_string": new, "replace_all": true});
    check("Edit", &edit, "/a.rs", false);
    let shown = details("Edit", &edit);
    let names: Vec<_> = shown.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["file_path", "old_string", "new_string", "replace_all"]
    );
    assert_eq!((&shown[1].1, &shown[2].1), (&old, &new));
    assert_eq!(shown[3].1, "true");
}

#[test]
fn details_show_a_whole_mcp_input_and_another_folder() {
    let input = json!({"query": "select 1", "then": "x".repeat(300)});
    let shown = details("mcp__db__run", &input);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].0, "input");
    assert_eq!(serde_json::from_str::<Value>(&shown[0].1).unwrap(), input);
    let moved = tool_details("Bash", &json!({"command": "make"}), Some("/other"));
    assert_eq!(moved[1].name, "cwd");
}

#[test]
fn details_are_absent_when_they_cannot_show_all() {
    let max = permission::MAX_BYTES;
    for (tool, input) in [
        (
            "Write",
            json!({"file_path": "/a", "content": "x".repeat(max)}),
        ),
        ("Write", json!({"file_path": "/a", "content": "a\u{202e}b"})),
        ("Write", json!({"file_path": "/a", "content": "a\r\nb"})),
        ("Bash", json!({"command": "ls", "workdir": "/etc"})),
        ("Bash", json!({"command": " \n"})),
        ("mcp__db__run", json!({"query": "a\u{200b}b"})),
        ("mcp__db__run", json!({"query": "x".repeat(max)})),
        ("mcp__db__run", Value::Null),
    ] {
        assert!(details(tool, &input).is_empty(), "{tool}");
    }
}

#[test]
fn an_mcp_or_unknown_tool_is_complete_only_when_all_its_input_shows() {
    let tool = "mcp__db__run";
    let body = "x".repeat(MAX_SUMMARY);
    // One known field and a second one that does not fit.
    let hidden = json!({"query": "select 1", "then": body});
    check(tool, &hidden, "select 1", false);
    let short = json!({"query": "select 1", "then": "drop"});
    check(tool, &short, r#"{"query":"select 1","then":"drop"}"#, true);
    check(tool, &json!({}), "{}", true);
    check(tool, &Value::Null, "", false);
    check("Agent", &json!({"prompt": body}), "", false);
}

#[test]
fn an_edit_is_complete_only_when_the_change_shows() {
    let edit =
        json!({"file_path": "/a", "old_string": "x\n", "new_string": "", "replace_all": true});
    check(
        "Edit",
        &edit,
        r#"/a [old_string: "x\n"] [new_string: ""] [replace_all: true]"#,
        true,
    );
    let write = json!({"file_path": "/a", "content": "hi"});
    check("Write", &write, r#"/a [content: "hi"]"#, true);
    // Too long: the path only, no part of the content.
    let long = json!({"file_path": "/a", "content": "x".repeat(500)});
    check("Write", &long, "/a", false);
    let patch = json!({"command": "*** Begin Patch\n+a"});
    check("apply_patch", &patch, "*** Begin Patch ⏎ +a", true);
}

#[test]
fn read_and_web_prompts_ignore_only_fields_that_shape_the_result() {
    let read = json!({"file_path": "/a", "offset": 3, "limit": 9});
    check("Read", &read, "/a", true);
    let fetch = json!({"url": "https://a.b", "prompt": "Summarize"});
    check("WebFetch", &fetch, "https://a.b", true);
    let grep = json!({"pattern": "key", "path": "/etc", "-i": true});
    check("Grep", &grep, r#"key [path: "/etc"]"#, true);
}

#[test]
fn hidden_characters_and_long_text_are_not_complete() {
    let bidi = json!({"command": "rm\u{202e} -rf /tmp/ok\u{2066}"});
    check("Bash", &bidi, "rm -rf /tmp/ok", false);
    check("Bash", &json!({"command": "ls\rrm x"}), "ls rm x", false);
    check("Bash", &json!({"command": " \n"}), "", false);
    let (long, complete) = tool_summary("Bash", &json!({"command": "x".repeat(500)}), None);
    assert_eq!((long.len(), complete), (MAX_SUMMARY, false));
}

#[test]
fn a_signal_of_an_older_helper_is_not_complete() {
    let old =
        json!({"kind": "open", "key": "k", "tool": "Bash", "summary": "ls", "truncated": false});
    let signal: PromptSignal = serde_json::from_value(old).unwrap();
    assert!(matches!(
        signal,
        PromptSignal::Open {
            complete: false,
            ..
        }
    ));
}

#[test]
fn signals_have_a_stable_wire_form() {
    let open = PromptSignal::Open {
        key: "k".into(),
        tool: "Bash".into(),
        summary: "ls".into(),
        truncated: Some(false),
        complete: true,
        details: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(&open).unwrap(),
        json!({"kind": "open", "key": "k", "tool": "Bash", "summary": "ls", "truncated": false, "complete": true})
    );
    assert_eq!(
        serde_json::to_value(PromptSignal::Reminder).unwrap(),
        json!({"kind": "reminder"})
    );
}
