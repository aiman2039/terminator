//! Agent chat records for the phone (`remote-terminal-v1`): the turns the
//! daemon parsed from the agent CLI's own conversation file, cut to fit
//! one transport message. Display only.

use serde::{Deserialize, Serialize};

/// Bytes kept of one turn's text on the phone.
pub const TEXT_BYTES: usize = 16 * 1024;
/// Bytes kept of a tool input or result on the phone.
pub const TOOL_BYTES: usize = 4 * 1024;
/// Bytes of turns in one `chat_turns` message.
pub const BATCH_BYTES: usize = 40 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
    Thinking,
    Tool,
    Diff,
    Notice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub input_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_preview: Option<String>,
    #[serde(default)]
    pub error: bool,
}

/// One turn. The phone replaces a turn with the same `index`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub index: u64,
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unified: Option<String>,
}

impl ChatTurn {
    /// About how many bytes this turn takes as JSON.
    #[must_use]
    pub fn weight(&self) -> usize {
        let tool = self.tool.as_ref().map_or(0, |t| {
            t.name
                .len()
                .saturating_add(t.summary.len())
                .saturating_add(t.input_preview.len())
                .saturating_add(t.result_preview.as_ref().map_or(0, String::len))
        });
        [
            self.text.as_ref().map_or(0, String::len),
            self.path.as_ref().map_or(0, String::len),
            self.unified.as_ref().map_or(0, String::len),
            tool,
            96,
        ]
        .iter()
        // JSON escapes can double a byte; count it twice.
        .fold(0usize, |sum, n| sum.saturating_add(n.saturating_mul(2)))
    }
}

/// `text` cut to `max` bytes on a character boundary, with a mark.
#[must_use]
pub fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let mut out = text.get(..end).unwrap_or_default().to_owned();
    out.push_str("\n… (truncated)");
    out
}

/// Splits turns into messages of at most [`BATCH_BYTES`] (one turn may be
/// alone in a message).
#[must_use]
pub fn batches(turns: Vec<ChatTurn>) -> Vec<Vec<ChatTurn>> {
    let mut out: Vec<Vec<ChatTurn>> = Vec::new();
    let mut current = Vec::new();
    let mut size = 0usize;
    for turn in turns {
        let weight = turn.weight();
        if !current.is_empty() && size.saturating_add(weight) > BATCH_BYTES {
            out.push(std::mem::take(&mut current));
            size = 0;
        }
        size = size.saturating_add(weight);
        current.push(turn);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}
