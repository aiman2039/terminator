use super::*;

const CLAUDE: &str = include_str!("../../../tests/fixtures/transcript/claude.jsonl");
const CODEX: &str = include_str!("../../../tests/fixtures/transcript/codex.jsonl");

fn parse(agent: Agent, text: &str) -> Vec<Turn> {
    let mut transcript = Transcript::default();
    for line in text.lines() {
        transcript.push_line(agent, line);
    }
    transcript.turns().cloned().collect()
}

fn tool(turn: &Turn) -> &Tool {
    match turn {
        Turn::Tool(tool) => tool,
        other => panic!("not a tool: {other:?}"),
    }
}

#[test]
fn claude_golden_transcript_skips_meta_sidechain_unknown_and_malformed_records() {
    let turns = parse(Agent::Claude, CLAUDE);
    assert_eq!(turns.len(), 7, "{turns:#?}");
    assert_eq!(
        turns[0],
        Turn::User("Fix the bug in parser.rs ✓ ünïcode 日本".into())
    );
    assert_eq!(turns[1], Turn::Thinking("Let me look.".into()));
    assert_eq!(
        turns[2],
        Turn::Assistant("I will **read** the file.".into())
    );
    let bash = tool(&turns[3]);
    assert_eq!(
        (bash.name.as_str(), bash.summary.as_str()),
        ("Bash", "cargo test")
    );
    assert!(bash.input_preview.contains("cargo test"));
    assert_eq!(bash.result_preview.as_deref(), Some("ok"));
    assert!(!bash.error);
    let read = tool(&turns[4]);
    assert_eq!(read.summary, "/w/a.rs");
    assert_eq!(read.result_preview.as_deref(), Some("line1\nline2"));
    assert!(read.error);
    assert_eq!(turns[5], Turn::Notice("Conversation compacted".into()));
    assert_eq!(turns[6], Turn::Assistant("Done.".into()));
}

#[test]
fn codex_golden_transcript_reads_response_items_and_patches() {
    let turns = parse(Agent::Codex, CODEX);
    assert_eq!(turns.len(), 8, "{turns:#?}");
    assert_eq!(turns[0], Turn::User("Add a test".into()));
    assert_eq!(turns[1], Turn::Thinking("Thinking about tests".into()));
    let shell = tool(&turns[2]);
    assert_eq!(
        (shell.name.as_str(), shell.summary.as_str()),
        ("shell", "bash -lc ls")
    );
    assert_eq!(shell.result_preview.as_deref(), Some("a.rs\n"));
    assert!(!shell.error);
    let exec = tool(&turns[3]);
    assert_eq!(
        (exec.name.as_str(), exec.summary.as_str()),
        ("exec", "run()")
    );
    assert_eq!(exec.result_preview.as_deref(), Some("Script completed"));
    assert_eq!(
        turns[4],
        Turn::Diff {
            path: "src/a.rs".into(),
            unified: "@@\n-old\n+new\n".into()
        }
    );
    assert_eq!(
        turns[5],
        Turn::Diff {
            path: "b.rs".into(),
            unified: "+hi\n".into()
        }
    );
    assert_eq!(turns[6], Turn::Assistant("All **done** — 完了".into()));
    assert_eq!(turns[7], Turn::Notice("Conversation compacted.".into()));
}

#[test]
fn codex_failed_command_and_moved_or_deleted_files_show() {
    let lines = [
        r#"{"type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"apply_patch\",\"*** Begin Patch\\n*** Update File: a\\n*** Move to: b\\n*** Delete File: c\\n*** End Patch\"]}","call_id":"p"}}"#,
        r#"{"type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"false\"]}","call_id":"f"}}"#,
        r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"f","output":"{\"output\":\"boom\",\"metadata\":{\"exit_code\":1}}"}}"#,
    ];
    let turns = parse(Agent::Codex, &lines.join("\n"));
    assert_eq!(
        turns[0],
        Turn::Diff {
            path: "b".into(),
            unified: "(moved from a)\n".into()
        }
    );
    assert_eq!(
        turns[1],
        Turn::Diff {
            path: "c".into(),
            unified: "(deleted)\n".into()
        }
    );
    assert!(tool(&turns[2]).error);
}

#[test]
fn long_messages_and_results_are_capped_on_a_character_boundary() {
    let long = "é".repeat(MESSAGE_BYTES);
    let user = serde_json::json!({"type":"user","message":{"content": long}}).to_string();
    let call = serde_json::json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","id":"t","name":"Bash","input":{"command":"x"}}]}})
    .to_string();
    let result = serde_json::json!({"type":"user","message":{"content":[
        {"type":"tool_result","tool_use_id":"t","content":"r".repeat(RESULT_BYTES * 2)}]}})
    .to_string();
    let turns = parse(Agent::Claude, &[user, call, result].join("\n"));
    let Turn::User(text) = &turns[0] else {
        panic!("{:?}", turns[0]);
    };
    assert!(text.len() <= MESSAGE_BYTES + 32 && text.ends_with("(truncated)"));
    let preview = tool(&turns[1]).result_preview.clone().unwrap();
    assert!(preview.len() <= RESULT_BYTES + 32 && preview.ends_with("(truncated)"));
}

#[test]
fn only_the_newest_turns_are_kept_and_results_of_dropped_calls_are_ignored() {
    let mut transcript = Transcript::default();
    let call = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"old","name":"Bash","input":{}}]}}"#;
    transcript.push_line(Agent::Claude, call);
    for n in 0..MAX_TURNS + 10 {
        let line = serde_json::json!({"type":"user","message":{"content": format!("p{n}")}});
        transcript.push_line(Agent::Claude, &line.to_string());
    }
    assert_eq!(transcript.len(), MAX_TURNS);
    let result = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"old","content":"late"}]}}"#;
    transcript.push_line(Agent::Claude, result);
    assert_eq!(transcript.len(), MAX_TURNS);
    assert!(transcript.turns().all(|turn| matches!(turn, Turn::User(_))));
    assert_eq!(
        transcript.turns().last(),
        Some(&Turn::User(format!("p{}", MAX_TURNS + 9)))
    );
}

#[test]
fn only_claude_code_and_codex_have_a_transcript() {
    assert_eq!(Agent::from_kind("claude"), Some(Agent::Claude));
    assert_eq!(Agent::from_kind("codex"), Some(Agent::Codex));
    assert_eq!(Agent::from_kind("gemini"), None);
}
