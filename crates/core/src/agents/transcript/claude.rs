//! Claude Code records: `user` (typed text or `tool_result` blocks),
//! `assistant` (`text`, `thinking`, `tool_use` blocks) and `system`
//! (a note). Sub-agent (`isSidechain`) and meta records are not shown.
use super::{
    MESSAGE_BYTES, Tool, Transcript, Turn, cap, input_preview, input_summary, result_text, typed,
};
use serde_json::Value;

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub(super) fn record(value: &Value, out: &mut Transcript) {
    if flag(value, "isSidechain") || flag(value, "isMeta") {
        return;
    }
    match value.get("type").and_then(Value::as_str) {
        Some(role @ ("user" | "assistant")) => {
            if let Some(message) = value.get("message") {
                message_turns(role, message, out);
            }
        }
        Some("system") => {
            if let Some(text) = value.get("content").and_then(Value::as_str)
                && !text.trim().is_empty()
                && !text.trim_start().starts_with('<')
            {
                out.push(Turn::Notice(cap(text.trim(), MESSAGE_BYTES)));
            }
        }
        _ => {}
    }
}

/// One `message` object of the Anthropic shape (`role`, `content` blocks),
/// shared by Claude Code and Connor.
pub(super) fn message_turns(role: &str, message: &Value, out: &mut Transcript) {
    match role {
        "user" => {
            if let Some(content) = message.get("content") {
                user_content(content, out);
            }
        }
        "assistant" => assistant_content(message, out),
        _ => {}
    }
}

fn user_content(content: &Value, out: &mut Transcript) {
    match content {
        Value::String(text) => {
            if let Some(text) = typed(text) {
                out.push(Turn::User(text));
            }
        }
        Value::Array(blocks) => {
            for block in blocks {
                user_block(block, out);
            }
        }
        _ => {}
    }
}

fn user_block(block: &Value, out: &mut Transcript) {
    match block.get("type").and_then(Value::as_str) {
        Some("text") => {
            if let Some(text) = block.get("text").and_then(Value::as_str).and_then(typed) {
                out.push(Turn::User(text));
            }
        }
        Some("tool_result") => {
            let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                return;
            };
            let text = result_text(block.get("content").unwrap_or(&Value::Null));
            out.result(id, &text, flag(block, "is_error"));
        }
        _ => {}
    }
}

fn assistant_content(message: &Value, out: &mut Transcript) {
    let Some(blocks) = message.get("content").and_then(Value::as_array) else {
        return;
    };
    for block in blocks {
        let text = |key: &str| block.get(key).and_then(Value::as_str).map(str::trim);
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = text("text").filter(|t| !t.is_empty()) {
                    out.push(Turn::Assistant(cap(text, MESSAGE_BYTES)));
                }
            }
            Some("thinking") => {
                if let Some(text) = text("thinking").filter(|t| !t.is_empty()) {
                    out.push(Turn::Thinking(cap(text, MESSAGE_BYTES)));
                }
            }
            Some("tool_use") => tool_use(block, out),
            _ => {}
        }
    }
}

fn tool_use(block: &Value, out: &mut Transcript) {
    let name = block
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_owned();
    let input = block.get("input").unwrap_or(&Value::Null);
    out.call(
        block.get("id").and_then(Value::as_str),
        Tool {
            name,
            summary: input_summary(input),
            input_preview: input_preview(input),
            ..Tool::default()
        },
    );
}
