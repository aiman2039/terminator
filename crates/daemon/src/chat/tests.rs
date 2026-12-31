#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test helpers"
)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use terminator_core::chat::{ChatItem, ChatState, ChatStatus, MAX_REPLY, ToolStatus};

use super::runtime::{NewRuntime, Runtime};
use super::{Chats, Open, open};
use crate::server::relock;

struct Talk {
    runtime: Runtime,
    lines: Receiver<String>,
}

impl Talk {
    fn new(thread: Option<&str>) -> Self {
        let mut runtime = Runtime::new(NewRuntime {
            chat: "c".into(),
            project: "p".into(),
            folder: "/repo".into(),
            thread: thread.map(ToOwned::to_owned),
            trust: false,
            revision: 0,
        });
        let (sender, lines) = channel();
        runtime.connect(sender);
        Self { runtime, lines }
    }

    /// A chat with an open session.
    fn ready() -> Self {
        let mut talk = Self::new(None);
        let id = talk.next()["id"].clone();
        talk.result(&id, json!({"protocolVersion": 1}));
        let id = talk.next()["id"].clone();
        talk.result(
            &id,
            json!({"sessionId": "t1", "configOptions": [{"id": "model", "currentValue": "cli:claude",
                "options": [{"value": "cli:claude", "name": "Claude Code"},
                            {"value": "cli:codex", "name": "Codex"}]}]}),
        );
        assert_eq!(talk.runtime.status, ChatStatus::Ready);
        talk
    }

    fn next(&self) -> Value {
        serde_json::from_str(&self.lines.try_recv().expect("a line for the agent")).unwrap()
    }

    fn say(&mut self, message: Value) {
        self.runtime.receive(&message.to_string());
    }

    fn result(&mut self, id: &Value, result: Value) {
        self.say(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn update(&mut self, update: Value) {
        self.say(json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": "t1", "update": update}}));
    }

    fn chunk(&mut self, kind: &str, text: &str) {
        self.update(json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}}));
    }

    fn ask(&mut self) {
        self.say(
            json!({"jsonrpc": "2.0", "id": "ask-1", "method": "session/request_permission",
            "params": {"sessionId": "t1", "toolCall": {"toolCallId": "x", "title": "Run ls",
                "rawInput": {"command": "ls -la"}},
              "options": [{"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                          {"optionId": "no", "name": "Deny", "kind": "reject_once"}]}}),
        );
    }

    fn items(&self) -> Vec<ChatItem> {
        let mut entries = self.runtime.snapshot(0).entries;
        entries.sort_by_key(|e| e.index);
        entries.into_iter().map(|e| e.item).collect()
    }
}

#[test]
fn a_reply_streams_into_one_item_and_polls_read_only_the_change() {
    let mut talk = Talk::ready();
    talk.runtime.send("hi".into()).unwrap();
    let prompt = talk.next();
    assert_eq!(prompt["method"], "session/prompt");
    assert_eq!(prompt["params"]["prompt"][0]["text"], "hi");
    assert_eq!(talk.runtime.status, ChatStatus::Working);
    assert!(talk.runtime.send("again".into()).is_err());
    let before = talk.runtime.revision;
    talk.chunk("agent_message_chunk", "Hel");
    talk.chunk("agent_message_chunk", "lo");
    let state = talk.runtime.snapshot(before);
    assert_eq!(state.entries.len(), 1);
    assert_eq!(state.entries[0].index, 1);
    assert_eq!(state.entries[0].item, ChatItem::Agent("Hello".into()));
    talk.result(&prompt["id"], json!({"stopReason": "end_turn"}));
    assert_eq!(talk.runtime.status, ChatStatus::Ready);
}

#[test]
fn a_tool_call_updates_in_place() {
    let mut talk = Talk::ready();
    talk.update(
        json!({"sessionUpdate": "tool_call", "toolCallId": "a", "title": "Edit a.txt",
        "status": "in_progress"}),
    );
    talk.chunk("agent_message_chunk", "done");
    talk.update(
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "a", "status": "completed",
        "content": [{"type": "diff", "path": "a.txt", "oldText": "1", "newText": "2"},
                    {"type": "content", "content": {"type": "text", "text": "ok"}}]}),
    );
    let items = talk.items();
    assert_eq!(items.len(), 2);
    let ChatItem::Tool(tool) = &items[0] else {
        panic!("{items:?}")
    };
    assert_eq!(tool.title, "Edit a.txt");
    assert_eq!(tool.status, ToolStatus::Done);
    assert_eq!(tool.output, "ok");
    assert_eq!(tool.diffs[0].old.as_deref(), Some("1"));
}

#[test]
fn a_permission_waits_for_a_known_answer() {
    let mut talk = Talk::ready();
    talk.runtime.send("go".into()).unwrap();
    talk.next();
    talk.ask();
    let permission = talk.runtime.snapshot(0).permission.unwrap();
    assert_eq!(permission.detail, "ls -la");
    assert!(permission.options[0].allow && !permission.options[1].allow);
    assert!(talk.runtime.answer(permission.id, Some("other")).is_err());
    assert!(
        talk.runtime
            .answer(permission.id.wrapping_add(1), Some("yes"))
            .is_err()
    );
    talk.runtime.answer(permission.id, Some("yes")).unwrap();
    let reply = talk.next();
    assert_eq!(reply["id"], "ask-1");
    assert_eq!(reply["result"]["outcome"]["optionId"], "yes");
    assert!(talk.runtime.snapshot(0).permission.is_none());
    assert!(talk.runtime.answer(permission.id, Some("yes")).is_err());
}

#[test]
fn stop_cancels_the_reply_and_its_permission() {
    let mut talk = Talk::ready();
    talk.runtime.send("go".into()).unwrap();
    let prompt = talk.next();
    talk.ask();
    talk.runtime.cancel();
    assert_eq!(talk.next()["method"], "session/cancel");
    assert_eq!(talk.next()["result"]["outcome"]["outcome"], "cancelled");
    talk.result(&prompt["id"], json!({"stopReason": "cancelled"}));
    assert!(
        matches!(talk.items().last(), Some(ChatItem::Notice { text, .. }) if text == "Stopped")
    );
}

#[test]
fn a_closed_tab_ends_the_chat_after_its_reply_and_allows_nothing() {
    let mut talk = Talk::ready();
    talk.runtime.send("go".into()).unwrap();
    let prompt = talk.next();
    talk.runtime.close();
    assert!(!talk.runtime.stopping());
    talk.ask();
    assert_eq!(talk.next()["result"]["outcome"]["outcome"], "cancelled");
    talk.result(&prompt["id"], json!({"stopReason": "end_turn"}));
    assert!(talk.runtime.stopping());
    assert!(!talk.runtime.usable());
}

#[test]
fn the_agent_changes_and_only_to_a_listed_one() {
    let mut talk = Talk::ready();
    assert!(talk.runtime.select_model("cli:other").is_err());
    talk.runtime.select_model("cli:codex").unwrap();
    assert!(talk.runtime.snapshot(0).switching);
    assert!(talk.runtime.send("too early".into()).is_err());
    let request = talk.next();
    assert_eq!(request["method"], "session/set_config_option");
    assert_eq!(request["params"]["value"], "cli:codex");
    talk.result(
        &request["id"],
        json!({"configOptions": [{"id": "model", "currentValue": "cli:codex",
            "options": [{"value": "cli:codex", "name": "Codex"}]}]}),
    );
    let state = talk.runtime.snapshot(0);
    assert_eq!(state.model, "cli:codex");
    assert!(!state.switching);
}

#[test]
fn a_saved_thread_loads_and_an_untrusted_folder_asks() {
    let mut talk = Talk::new(Some("old"));
    let id = talk.next()["id"].clone();
    talk.result(&id, json!({}));
    let load = talk.next();
    assert_eq!(load["method"], "session/load");
    assert_eq!(load["params"]["sessionId"], "old");
    talk.chunk("user_message_chunk", "q");
    talk.chunk("agent_message_chunk", "a");
    assert_eq!(talk.items().len(), 2);
    talk.say(
        json!({"jsonrpc": "2.0", "id": load["id"], "error": {"code": -32602,
        "message": "repo `/repo` is not trusted, so ..."}}),
    );
    assert_eq!(talk.runtime.status, ChatStatus::NeedsTrust);
    assert!(talk.runtime.stopping());
    talk.runtime.ended("stopped".into());
    assert_eq!(talk.runtime.status, ChatStatus::NeedsTrust);
}

#[test]
fn a_long_chat_arrives_in_parts() {
    let mut talk = Talk::ready();
    let part = "x".repeat(MAX_REPLY / 5);
    for index in 0..8 {
        talk.update(
            json!({"sessionUpdate": "agent_message_chunk", "messageId": format!("m{index}"),
            "content": {"type": "text", "text": part}}),
        );
    }
    let mut since = 0;
    let mut seen = Vec::new();
    loop {
        let state = talk.runtime.snapshot(since);
        seen.extend(state.entries.iter().map(|e| e.index));
        since = state.revision;
        if !state.more {
            break;
        }
    }
    assert_eq!(seen, (0..8).collect::<Vec<_>>());
    assert_eq!(since, talk.runtime.revision);
}

/// An agent that answers each request by its order, and echoes nothing.
const FAKE: &str = r#"#!/bin/sh
read -r line
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{}}'
read -r line
case "$line" in *session/load*) echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"before"}}}}' ;; esac
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"t9"}}'
read -r line || exit 0
echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"'"$PWD $CONNOR_TRUST_REPO"'"}}}}'
echo "went wrong" >&2
exit 3
"#;

fn request(program: PathBuf, folder: &Path, trust: bool) -> Open {
    Open {
        chat: "c".into(),
        project: "p".into(),
        folder: folder.to_path_buf(),
        thread: None,
        trust,
        program: Some(program),
    }
}

fn wait(chats: &Chats, done: impl Fn(&ChatState) -> bool) -> ChatState {
    let handle = std::sync::Arc::clone(relock(chats).get("c").unwrap());
    let start = Instant::now();
    loop {
        let state = handle.read(|r| r.snapshot(0));
        if done(&state) {
            return state;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{state:?}");
        handle.wait_newer(state.revision, Duration::from_millis(200));
    }
}

#[test]
fn a_program_that_stops_says_why_and_starts_again_with_its_thread() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let program = folder.join("connor");
    std::fs::write(&program, FAKE).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let chats = Chats::default();
    let first = open(&chats, request(program.clone(), &folder, true)).unwrap();
    wait(&chats, |s| s.status == ChatStatus::Ready);
    // Opening a running chat does not start another program.
    let again = open(&chats, request(program.clone(), &folder, true)).unwrap();
    assert_eq!(again.run, first.run);
    let handle = std::sync::Arc::clone(relock(&chats).get("c").unwrap());
    handle.update(|r| r.send("go".into())).unwrap();
    let state = wait(&chats, |s| s.status == ChatStatus::Failed);
    assert!(state.error.as_deref().unwrap().contains("went wrong"));
    assert_eq!(
        state.entries[1].item,
        ChatItem::Agent(format!("{} 1", folder.display()))
    );
    let next = open(&chats, request(program, &folder, false)).unwrap();
    assert_ne!(next.run, first.run);
    assert!(next.revision > state.revision);
    let state = wait(&chats, |s| s.status == ChatStatus::Ready);
    assert_eq!(state.entries[0].item, ChatItem::User("before".into()));
    relock(&chats).get("c").unwrap().update(Runtime::close);
}

#[test]
fn a_closed_tab_with_a_running_reply_refuses_a_second_worker() {
    let chats = Chats::default();
    let mut talk = Talk::ready();
    talk.runtime.send("go".into()).unwrap();
    talk.runtime.close();
    relock(&chats).insert(
        "c".into(),
        std::sync::Arc::new(super::Handle::new(talk.runtime)),
    );
    let mut resume = request("unused".into(), Path::new("/repo"), false);
    resume.project = "p".into();
    resume.thread = Some("t1".into());
    resume.chat = "other".into();
    assert!(open(&chats, resume).is_err());
    assert_eq!(relock(&chats).len(), 1);
}

#[test]
fn a_missing_program_is_a_failure_with_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let chats = Chats::default();
    open(
        &chats,
        request(dir.path().join("no-connor"), dir.path(), false),
    )
    .unwrap();
    let state = wait(&chats, |s| s.status == ChatStatus::Failed);
    assert!(state.error.unwrap().contains("no-connor"));
}
