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

/// The input field a person reads first (a command, a file, a URL), as one
/// short line without control, format or BiDi characters, and whether it was
/// cut at [`MAX_SUMMARY`]. Empty when there is none.
#[must_use]
pub fn tool_summary(input: &Value) -> (String, bool) {
    const FIELDS: [&str; 7] = [
        "command",
        "file_path",
        "path",
        "url",
        "pattern",
        "query",
        "description",
    ];
    let text = FIELDS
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
        .unwrap_or_default();
    terminator_relay_proto::text::one_line(&text, MAX_SUMMARY)
}

/// `text` with control characters as spaces and invisible format/BiDi
/// characters removed, trimmed, at most `max` chars; returns whether visible
/// characters were cut.
#[must_use]
pub fn one_line(text: &str, max: usize) -> (String, bool) {
    terminator_relay_proto::text::one_line(text, max)
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn summary_is_one_short_line_of_the_main_field() {
        assert_eq!(
            tool_summary(&json!({"command": "cargo test\n--all", "x": 1})),
            ("cargo test --all".to_owned(), false)
        );
        assert_eq!(
            tool_summary(&json!({"command": ["bash", "-lc", "ls"]})),
            ("bash -lc ls".to_owned(), false)
        );
        assert_eq!(
            tool_summary(&json!({"file_path": "/a/b.rs"})),
            ("/a/b.rs".to_owned(), false)
        );
        assert_eq!(tool_summary(&json!({"other": 1})), (String::new(), false));
        let (long, cut) = tool_summary(&json!({"command": "x".repeat(500)}));
        assert_eq!((long.len(), cut), (MAX_SUMMARY, true));
        let (hidden, hidden_cut) =
            tool_summary(&json!({"command": "rm\u{202e} -rf /tmp/ok\u{2066}"}));
        assert_eq!((hidden.as_str(), hidden_cut), ("rm -rf /tmp/ok", false));
    }

    #[test]
    fn signals_have_a_stable_wire_form() {
        let open = PromptSignal::Open {
            key: "k".into(),
            tool: "Bash".into(),
            summary: "ls".into(),
            truncated: Some(false),
        };
        assert_eq!(
            serde_json::to_value(&open).unwrap(),
            json!({"kind": "open", "key": "k", "tool": "Bash", "summary": "ls", "truncated": false})
        );
        assert_eq!(
            serde_json::to_value(PromptSignal::Reminder).unwrap(),
            json!({"kind": "reminder"})
        );
    }
}
