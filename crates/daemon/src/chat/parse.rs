//! Reads the JSON of the Agent Client Protocol into chat types. Every field
//! comes from another program, so missing or odd ones become defaults.

use serde_json::Value;
use terminator_core::chat::{
    ChatItem, Choice, FileDiff, MAX_TEXT, Permission, PermissionOption, ToolItem, ToolStatus,
};

/// Adds `more` to `text` up to [`MAX_TEXT`] bytes.
pub(super) fn append(text: &mut String, more: &str) {
    let room = MAX_TEXT.saturating_sub(text.len());
    text.push_str(clip(more, room));
}

/// The start of `text`, at most `limit` bytes.
fn clip(text: &str, limit: usize) -> &str {
    text.get(..text.floor_char_boundary(limit)).unwrap_or(text)
}

fn string(value: &Value, key: &str) -> String {
    let text = value.get(key).and_then(Value::as_str).unwrap_or_default();
    clip(text, MAX_TEXT).to_owned()
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// The present value and the entries of the option `model`.
pub(super) fn models(value: &Value) -> Option<(String, Vec<Choice>)> {
    let option = list(value, "configOptions").find(|o| string(o, "id") == "model")?;
    let mut choices = Vec::new();
    for entry in list(option, "options") {
        // An entry is one choice, or a named group of them.
        let group: Vec<&Value> = list(entry, "options").collect();
        for choice in if group.is_empty() { vec![entry] } else { group } {
            choices.push(Choice {
                value: string(choice, "value"),
                name: string(choice, "name"),
            });
        }
    }
    choices.retain(|c| !c.value.is_empty());
    Some((string(option, "currentValue"), choices))
}

/// A piece of message text: which item it makes, and the text.
pub(super) fn chunk(kind: &str, update: &Value) -> Option<ChatItem> {
    let content = update.get("content")?;
    let text = match content.get("type").and_then(Value::as_str) {
        Some("text") => string(content, "text"),
        Some("image") => "[image]".to_owned(),
        _ => return None,
    };
    match kind {
        "user_message_chunk" => Some(ChatItem::User(text)),
        "agent_message_chunk" => Some(ChatItem::Agent(text)),
        "agent_thought_chunk" => Some(ChatItem::Thought(text)),
        _ => None,
    }
}

/// Puts what a `tool_call` or `tool_call_update` says into `tool`. Fields
/// that it does not have stay.
pub(super) fn tool(tool: &mut ToolItem, update: &Value) {
    let title = string(update, "title");
    if !title.is_empty() {
        tool.title = title;
    }
    match update.get("status").and_then(Value::as_str) {
        Some("completed") => tool.status = ToolStatus::Done,
        Some("failed") => tool.status = ToolStatus::Failed,
        Some(_) => tool.status = ToolStatus::Running,
        None => {}
    }
    if let Some(input) = update.get("rawInput").filter(|v| !v.is_null()) {
        tool.input = raw(input);
    }
    if update.get("content").is_some_and(Value::is_array) {
        (tool.output, tool.diffs) = content(update);
    }
}

/// JSON for a person: a lone string or `command` as it is.
fn raw(value: &Value) -> String {
    let command = value
        .get("command")
        .filter(|_| value.as_object().is_some_and(|o| o.len() == 1));
    let text = match command.unwrap_or(value) {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    clip(&text, MAX_TEXT).to_owned()
}

/// The text and the file changes of a tool call.
fn content(value: &Value) -> (String, Vec<FileDiff>) {
    let mut text = String::new();
    let mut diffs = Vec::new();
    for item in list(value, "content") {
        match item.get("type").and_then(Value::as_str) {
            Some("diff") => diffs.push(FileDiff {
                path: string(item, "path"),
                old: item
                    .get("oldText")
                    .and_then(Value::as_str)
                    .map(|t| clip(t, MAX_TEXT).to_owned()),
                new: string(item, "newText"),
            }),
            Some("content") => {
                if let Some(inner) = item.get("content") {
                    if !text.is_empty() {
                        append(&mut text, "\n");
                    }
                    append(&mut text, &string(inner, "text"));
                }
            }
            _ => {}
        }
    }
    (text, diffs)
}

pub(super) fn permission(id: u64, params: &Value) -> Permission {
    let mut call = ToolItem::default();
    if let Some(update) = params.get("toolCall") {
        tool(&mut call, update);
    }
    let detail = [call.input, call.output]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Permission {
        id,
        title: call.title,
        detail,
        diffs: call.diffs,
        options: list(params, "options")
            .map(|o| PermissionOption {
                id: string(o, "optionId"),
                name: string(o, "name"),
                allow: string(o, "kind").starts_with("allow"),
            })
            .collect(),
    }
}

/// The text of a JSON-RPC error: `message`, and `data` when it says more.
pub(super) fn error(error: &Value) -> String {
    let message = string(error, "message");
    let data = match error.get("data") {
        Some(Value::String(text)) => clip(text, MAX_TEXT).to_owned(),
        Some(Value::Object(map)) => map
            .get("message")
            .or_else(|| map.get("details"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    };
    match (message.is_empty(), data.is_empty()) {
        (_, true) if !message.is_empty() => message,
        (true, false) => data,
        (false, false) if message.contains(&data) => message,
        (false, false) => format!("{message}: {data}"),
        _ => "The agent sent an error without a text".to_owned(),
    }
}
