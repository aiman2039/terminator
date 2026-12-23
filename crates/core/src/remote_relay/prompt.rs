//! Permission prompts as hooks report them (`permission-reply-v1`).
//!
//! The hook helper turns an agent's own hook input into a [`PromptSignal`]:
//! the tool name, a short summary and a key (a hash of the tool name and
//! its input; the raw input never leaves the helper). The daemon keeps the
//! open prompts per agent run from these signals only, never from terminal
//! text, and the iPhone app may answer a prompt only while exactly one is
//! open.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use terminator_relay_proto::permission::{self, Field};

/// The daemon answers phone `allow` and `deny` with keystrokes.
pub const CAPABILITY: &str = "permission-reply-v1";
/// Longest tool name kept.
pub const MAX_TOOL: usize = 64;
/// Longest summary kept, in characters.
pub const MAX_SUMMARY: usize = 160;
const KEY_LEN: usize = 32;

/// What one hook event says about permission prompts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PromptSignal {
    /// `PermissionRequest`: a prompt for this tool call opened.
    Open {
        key: String,
        tool: String,
        summary: String,
        /// The tool name or summary was cut at its display limit. `None`
        /// comes from an older hook helper that did not prove truncation;
        /// the daemon treats it as untrusted for Allow.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        truncated: Option<bool>,
        /// The helper checked every input field: the summary shows all that
        /// changes what the call does. False from an older helper, which
        /// showed one field and did not report the others: no Allow.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        complete: bool,
        /// Every part of the call in full ([`tool_details`]); empty when
        /// they cannot be shown. Only the memory of the open prompt keeps
        /// them: never the spool, SQLite, a push or a log.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        details: Vec<Field>,
    },
    /// `PostToolUse` or `PostToolUseFailure`: this tool call ended.
    Close { key: String },
    /// The turn ended, a prompt was submitted or the agent was interrupted:
    /// no prompt is open any more.
    ClearAll,
    /// A late reminder of a prompt (Claude Code's `permission_prompt`
    /// notification, about 6 s later). It never opens a prompt and never
    /// counts as a newer event.
    Reminder,
}

impl PromptSignal {
    /// Removes the full details, before the signal goes anywhere but the
    /// memory of the open prompt.
    pub fn drop_details(&mut self) {
        if let Self::Open { details, .. } = self {
            *details = Vec::new();
        }
    }

    /// Fields past the limits a hook helper writes.
    #[must_use]
    pub fn too_large(&self) -> bool {
        match self {
            Self::Open {
                key, tool, summary, ..
            } => {
                key.len() > KEY_LEN || tool.len() > MAX_TOOL * 4 || summary.len() > MAX_SUMMARY * 4
            }
            Self::Close { key } => key.len() > KEY_LEN,
            Self::ClearAll | Self::Reminder => false,
        }
    }
}

/// A key for one tool call: 16 bytes of SHA-256 over the tool name and its
/// input, as hex. Equal calls have equal keys.
#[must_use]
pub fn tool_key(tool: &str, input: &Value) -> String {
    let mut hash = Sha256::new();
    hash.update(tool.as_bytes());
    hash.update([0]);
    hash.update(input.to_string().as_bytes());
    hash.finalize()
        .iter()
        .take(KEY_LEN / 2)
        .fold(String::with_capacity(KEY_LEN), |mut key, b| {
            use std::fmt::Write;
            let _ = write!(key, "{b:02x}");
            key
        })
}

/// How the input of a known built-in tool is shown. A field in none of the
/// lists is unknown, so the summary is not complete.
struct Fields {
    /// Shown first, without its name.
    main: &'static str,
    /// Change what the call does: shown by name when set.
    shown: &'static [&'static str],
    /// Change only the label, the wait or the form of the result.
    harmless: &'static [&'static str],
}

/// The built-in tools of Claude Code and Codex (which reports its shell as
/// `Bash`), by the names and input fields that their hooks report.
fn known_tool(tool: &str) -> Option<Fields> {
    let (main, shown, harmless): (_, &[_], &[_]) = match tool {
        "Bash" | "PowerShell" => (
            "command",
            &[
                "run_in_background",
                "dangerouslyDisableSandbox",
                "sandbox_permissions",
            ],
            &["description", "timeout"],
        ),
        "apply_patch" => ("command", &[], &[]),
        "Edit" => (
            "file_path",
            &["old_string", "new_string", "replace_all"],
            &[],
        ),
        "Write" => ("file_path", &["content"], &[]),
        "NotebookEdit" => (
            "notebook_path",
            &["edit_mode", "cell_id", "cell_type", "new_source"],
            &[],
        ),
        "Read" => (
            "file_path",
            &[],
            &["offset", "limit", "pages", "allow_large"],
        ),
        "Glob" => ("pattern", &["path"], &[]),
        "Grep" => (
            "pattern",
            &["path", "glob", "type"],
            &[
                "output_mode",
                "-i",
                "-o",
                "-n",
                "-A",
                "-B",
                "-C",
                "context",
                "head_limit",
                "offset",
                "multiline",
            ],
        ),
        "WebFetch" => ("url", &[], &["prompt", "offset"]),
        "WebSearch" => ("query", &["allowed_domains", "blocked_domains"], &["mode"]),
        _ => return None,
    };
    Some(Fields {
        main,
        shown,
        harmless,
    })
}

/// Codex asks for network access under the tool name `Bash`; only the
/// description names the target.
const NETWORK_ACCESS: &str = "network-access ";

/// The text of a main field. A line break separates commands, so it stays
/// visible.
fn main_text(value: &Value) -> String {
    match value {
        Value::String(text) => text
            .trim_matches([' ', '\t', '\n'])
            .replace('\n', " ⏎ ")
            .replace('\t', " "),
        other => other.to_string(),
    }
}

/// Every part of a call that changes what it does, the main one first, or
/// `None` when a field is unknown or the main one is missing. The input of
/// an unknown tool (MCP included) is one part: all of it.
fn call_parts<'a>(
    tool: &str,
    input: &'a Value,
    folder: Option<&str>,
) -> Option<Vec<(&'static str, Cow<'a, Value>)>> {
    let object = input.as_object()?;
    let mut parts = Vec::new();
    if let Some(fields) = known_tool(tool) {
        let known = |name: &str| {
            name == fields.main || fields.shown.contains(&name) || fields.harmless.contains(&name)
        };
        if !object.keys().all(|name| known(name)) {
            return None;
        }
        let main = object.get(fields.main)?;
        if main.as_str().is_some_and(|text| text.trim().is_empty()) {
            return None;
        }
        parts.push((fields.main, Cow::Borrowed(main)));
        for name in fields.shown {
            match object.get(*name) {
                None | Some(Value::Null | Value::Bool(false)) => {}
                Some(value) => parts.push((name, Cow::Borrowed(value))),
            }
        }
        if let Some(target) = object.get("description")
            && target
                .as_str()
                .is_some_and(|t| t.starts_with(NETWORK_ACCESS))
        {
            parts.push(("description", Cow::Borrowed(target)));
        }
    } else {
        parts.push(("input", Cow::Borrowed(input)));
    }
    if let Some(folder) = folder {
        parts.push(("cwd", Cow::Owned(Value::String(folder.to_owned()))));
    }
    Some(parts)
}

/// The full details for the phone's permission screen
/// (`permission-details-v1`): each part of the call with its exact text (a
/// value that is no text as JSON). Empty when a field is unknown, a
/// character is hidden or they are over the limit: the phone then has no
/// full view.
#[must_use]
pub fn tool_details(tool: &str, input: &Value, folder: Option<&str>) -> Vec<Field> {
    let fields: Vec<Field> = call_parts(tool, input, folder)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, value)| Field {
            name: name.to_owned(),
            value: match value.as_ref() {
                // Over the limit already: do not copy a large file.
                Value::String(text) => text.get(..=permission::MAX_BYTES).unwrap_or(text).into(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            },
        })
        .collect();
    if permission::showable(tool, &fields) {
        fields
    } else {
        Vec::new()
    }
}

/// One line that shows everything that changes what the call does, or
/// `None` when a field is unknown, a character is hidden or it is too long.
fn complete_summary(tool: &str, input: &Value, folder: Option<&str>) -> Option<String> {
    use std::fmt::Write;
    let mut parts = call_parts(tool, input, folder)?.into_iter();
    let mut text = main_text(&parts.next()?.1);
    for (name, value) in parts {
        write!(text, " [{name}: {value}]").ok()?;
    }
    // Cleaning must change nothing: a hidden character or a cut is a
    // difference between what the phone shows and what the agent runs.
    (one_line(&text, MAX_SUMMARY) == (text.clone(), false)).then_some(text)
}

/// One short line for a tool call, without control, format or BiDi
/// characters, and whether it shows everything that changes what the call
/// does. `folder` is the folder of the call when it is not the agent's own.
/// When the full text does not fit, only the field a person reads first (a
/// command, a file, a URL) is kept; it is empty when there is none.
#[must_use]
pub fn tool_summary(tool: &str, input: &Value, folder: Option<&str>) -> (String, bool) {
    complete_summary(tool, input, folder).map_or_else(
        || (one_line(&first_field(input), MAX_SUMMARY).0, false),
        |text| (text, true),
    )
}

fn first_field(input: &Value) -> String {
    const FIELDS: [&str; 8] = [
        "command",
        "file_path",
        "notebook_path",
        "path",
        "url",
        "pattern",
        "query",
        "description",
    ];
    FIELDS
        .iter()
        .find_map(|field| match input.get(field)? {
            Value::String(text) => Some(text.clone()),
            Value::Array(parts) => Some(
                parts
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

/// `text` with control characters as spaces and invisible format/BiDi
/// characters removed, trimmed, at most `max` chars; returns whether visible
/// characters were cut.
#[must_use]
pub fn one_line(text: &str, max: usize) -> (String, bool) {
    terminator_relay_proto::text::one_line(text, max)
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
