//! Grok chat history (`chat_history.jsonl`): `user` typed text, `assistant`
//! text and `tool_calls`, `reasoning` summaries and `tool_result` records.
//! `system` records and injected context are not shown.
use super::{
    MESSAGE_BYTES, Tool, Transcript, Turn, cap, input_preview, input_summary, query, result_text,
};
use serde_json::Value;

pub(super) fn record(value: &Value, out: &mut Transcript) {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::trim);
    match text("type") {
        Some("user") => user(value, out),
        Some("assistant") => assistant(value, out),
        Some("reasoning") => {
            let summary = result_text(value.get("summary").unwrap_or(&Value::Null));
            if !summary.trim().is_empty() {
                out.push(Turn::Thinking(cap(summary.trim(), MESSAGE_BYTES)));
            }
        }
        Some("tool_result") => {
            if let Some(id) = text("tool_call_id") {
                let result = result_text(value.get("content").unwrap_or(&Value::Null));
                out.result(id, &result, false);
            }
        }
        _ => {}
    }
}

fn user(value: &Value, out: &mut Transcript) {
    let content = value.get("content").unwrap_or(&Value::Null);
    let text = result_text(content);
    if let Some(text) = query(&text) {
        out.push(Turn::User(text));
    }
}

fn assistant(value: &Value, out: &mut Transcript) {
    let text = result_text(value.get("content").unwrap_or(&Value::Null));
    let text = text.trim();
    if !text.is_empty() {
        out.push(Turn::Assistant(cap(text, MESSAGE_BYTES)));
    }
    let Some(calls) = value.get("tool_calls").and_then(Value::as_array) else {
        return;
    };
    for call in calls {
        let name = call
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("tool")
            .to_owned();
        let arguments = call
            .get("arguments")
            .and_then(Value::as_str)
            .unwrap_or("{}");
        let input = serde_json::from_str::<Value>(arguments)
            .unwrap_or_else(|_| Value::String(arguments.to_owned()));
        out.call(
            call.get("id").and_then(Value::as_str),
            Tool {
                name,
                summary: input_summary(&input),
                input_preview: input_preview(&input),
                ..Tool::default()
            },
        );
    }
}
