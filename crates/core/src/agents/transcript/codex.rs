//! Codex rollout records: `response_item` payloads (`message`,
//! `reasoning`, `function_call`, `custom_tool_call`, `local_shell_call` and
//! their outputs) and `compacted`. `apply_patch` calls become diffs.
//! `event_msg` records repeat the response items and are not read.
use super::{
    MESSAGE_BYTES, RESULT_BYTES, Tool, Transcript, Turn, cap, input_preview, input_summary,
    result_text, summary, typed,
};
use serde_json::Value;

pub(super) fn record(value: &Value, out: &mut Transcript) {
    match value.get("type").and_then(Value::as_str) {
        Some("response_item") => {
            if let Some(payload) = value.get("payload") {
                item(payload, out);
            }
        }
        Some("compacted") => out.push(Turn::Notice("Conversation compacted.".into())),
        _ => {}
    }
}

fn item(payload: &Value, out: &mut Transcript) {
    let text = |key: &str| payload.get(key).and_then(Value::as_str).unwrap_or_default();
    let id = payload.get("call_id").and_then(Value::as_str);
    match text("type") {
        "message" => message(payload, out),
        "reasoning" => {
            let parts = result_text(payload.get("summary").unwrap_or(&Value::Null));
            if !parts.trim().is_empty() {
                out.push(Turn::Thinking(cap(parts.trim(), MESSAGE_BYTES)));
            }
        }
        "function_call" => {
            let arguments = text("arguments");
            let input = serde_json::from_str::<Value>(arguments)
                .unwrap_or_else(|_| Value::String(arguments.to_owned()));
            call(id, text("name"), &input, out);
        }
        "custom_tool_call" => {
            call(id, text("name"), &Value::String(text("input").into()), out);
        }
        "local_shell_call" => {
            let input = payload.get("action").cloned().unwrap_or(Value::Null);
            call(id, "shell", &input, out);
        }
        "function_call_output" | "custom_tool_call_output" => {
            if let Some(id) = id {
                let (text, error) = output(payload.get("output").unwrap_or(&Value::Null));
                out.result(id, &text, error);
            }
        }
        _ => {}
    }
}

fn message(payload: &Value, out: &mut Transcript) {
    let content = result_text(payload.get("content").unwrap_or(&Value::Null));
    match payload.get("role").and_then(Value::as_str) {
        Some("user") => {
            // Injected instructions come as user messages too.
            if content.trim_start().starts_with("# AGENTS.md") {
                return;
            }
            if let Some(text) = typed(&content) {
                out.push(Turn::User(text));
            }
        }
        Some("assistant") if !content.trim().is_empty() => {
            out.push(Turn::Assistant(cap(content.trim(), MESSAGE_BYTES)));
        }
        _ => {}
    }
}

/// A tool call; `apply_patch` becomes one diff per file.
fn call(id: Option<&str>, name: &str, input: &Value, out: &mut Transcript) {
    if let Some(patch) = patch_text(name, input) {
        for (path, unified) in super::codex_patch::files(&patch) {
            out.push(Turn::Diff {
                path,
                unified: cap(&unified, MESSAGE_BYTES),
            });
        }
        return;
    }
    let summary = match input {
        Value::String(text) => summary(text.lines().next().unwrap_or_default()),
        other => input_summary(other),
    };
    out.call(
        id,
        Tool {
            name: if name.is_empty() { "tool" } else { name }.to_owned(),
            summary,
            input_preview: input_preview(input),
            ..Tool::default()
        },
    );
}

/// The patch of an `apply_patch` call: its raw input, an `input` field or
/// a `["apply_patch", PATCH]` command.
fn patch_text(name: &str, input: &Value) -> Option<String> {
    if name == "apply_patch" {
        return match input {
            Value::String(text) => Some(text.clone()),
            other => other.get("input")?.as_str().map(str::to_owned),
        };
    }
    let command = input.get("command")?.as_array()?;
    (command.first()?.as_str()? == "apply_patch")
        .then(|| command.get(1)?.as_str().map(str::to_owned))
        .flatten()
}

/// Output text and error flag. Older Codex wraps it as
/// `{"output": …, "metadata": {"exit_code": n}}` in a string.
fn output(value: &Value) -> (String, bool) {
    if let Value::String(text) = value
        && let Ok(inner) = serde_json::from_str::<Value>(text)
        && let Some(output) = inner.get("output")
    {
        let code = inner
            .get("metadata")
            .and_then(|m| m.get("exit_code"))
            .and_then(Value::as_i64);
        return (
            cap(&result_text(output), RESULT_BYTES),
            code.is_some_and(|c| c != 0),
        );
    }
    (cap(&result_text(value), RESULT_BYTES), false)
}
