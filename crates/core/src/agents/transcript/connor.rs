//! Connor thread records (`threads/<id>.jsonl`): `message` records carry one
//! Anthropic-shaped message (`user` typed text or tool results; `assistant`
//! text, thinking and tool calls), shared with Claude Code. `header` and
//! `state` records are not shown; a `notice` of a pruned conversation is.
use super::{Transcript, Turn, claude};
use serde_json::Value;

pub(super) fn record(value: &Value, out: &mut Transcript) {
    match value.get("type").and_then(Value::as_str) {
        Some("message") => {
            let Some(message) = value.get("message") else {
                return;
            };
            let Some(role) = message.get("role").and_then(Value::as_str) else {
                return;
            };
            claude::message_turns(role, message, out);
        }
        Some("notice")
            if value.pointer("/event/type").and_then(Value::as_str) == Some("pruned") =>
        {
            out.push(Turn::Notice("Conversation pruned.".into()));
        }
        _ => {}
    }
}
