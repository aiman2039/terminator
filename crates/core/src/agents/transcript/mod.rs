//! Transcript: a read-only, chat-style view of one agent conversation,
//! parsed from the file the agent CLI writes itself (Claude Code
//! `~/.claude/projects/<folder>/<id>.jsonl`, Codex
//! `$CODEX_HOME/sessions/…/rollout-…-<id>.jsonl`, Connor
//! `~/.connor/repos/<repo>/threads/<id>.jsonl`, Grok
//! `~/.grok/sessions/<folder>/<id>/chat_history.jsonl`, Cursor
//! `~/.cursor/chats/<folder>/<id>/store.db`). The file is found only
//! from the verified provider session id a hook reported, never by
//! recency. Parsers are pure and tolerant: unknown or malformed records
//! are ignored. Nothing is written and the result is never a lifecycle,
//! presence or input source.
mod claude;
mod codex;
mod codex_patch;
mod connor;
mod cursor;
mod grok;
mod locate;
mod source;
mod tail;
#[cfg(test)]
mod tail_tests;
#[cfg(test)]
mod tests;

pub use locate::locate;
pub use source::source;
pub use tail::Tail;

use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

/// Bytes read from the end of the file when a transcript opens.
pub const INITIAL_BYTES: u64 = 2 * 1024 * 1024;
/// Turns kept; the oldest go first.
pub const MAX_TURNS: usize = 500;
/// Bytes kept of one message.
pub const MESSAGE_BYTES: usize = 64 * 1024;
/// Bytes kept of one tool input or result.
pub const RESULT_BYTES: usize = 20 * 1024;
/// A longer line is skipped whole.
pub const LINE_BYTES: usize = 1024 * 1024;
/// Bytes read at most by one poll; the rest waits for the next one.
pub const READ_PER_POLL: u64 = 8 * 1024 * 1024;
/// How often a visible transcript checks its file.
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Characters of a one-line tool summary.
const SUMMARY_CHARS: usize = 120;

/// The agent CLI that wrote the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Connor,
    Cursor,
    Grok,
}

impl Agent {
    /// The agent for a hook `agent_kind`; `None` when it has no supported
    /// transcript file.
    #[must_use]
    pub fn from_kind(kind: &str) -> Option<Self> {
        match kind {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "connor" => Some(Self::Connor),
            "cursor" => Some(Self::Cursor),
            "grok" => Some(Self::Grok),
            _ => None,
        }
    }

    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Connor => "connor",
            Self::Cursor => "cursor",
            Self::Grok => "grok",
        }
    }
}

/// One entry of the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// A prompt the user typed.
    User(String),
    /// Agent text, markdown.
    Assistant(String),
    /// Agent reasoning; hidden by default.
    Thinking(String),
    /// One tool call and, once it arrives, its result.
    Tool(Tool),
    /// A file patch the agent applied.
    Diff { path: String, unified: String },
    /// A note from the CLI itself (compaction, a system message).
    Notice(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    /// One line: the command, path or pattern.
    pub summary: String,
    pub input_preview: String,
    pub result_preview: Option<String>,
    pub error: bool,
}

/// The parsed turns of one file, bounded.
#[derive(Clone, Debug, Default)]
pub struct Transcript {
    turns: VecDeque<Turn>,
    /// Absolute index of `turns[0]`.
    first: u64,
    /// Tool call id to the absolute index of its turn.
    calls: HashMap<String, u64>,
    /// Lines skipped because they were longer than [`LINE_BYTES`].
    pub skipped: usize,
}

impl Transcript {
    pub fn turns(&self) -> impl Iterator<Item = &Turn> {
        self.turns.iter()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.turns.len()
    }

    /// Absolute index of the oldest kept turn; later turns count up from it.
    #[must_use]
    pub fn first(&self) -> u64 {
        self.first
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// Parses one JSONL record. Malformed or unknown records are ignored.
    pub fn push_line(&mut self, agent: Agent, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return;
        };
        match agent {
            Agent::Claude => claude::record(&value, self),
            Agent::Codex => codex::record(&value, self),
            Agent::Connor => connor::record(&value, self),
            Agent::Cursor => {}
            Agent::Grok => grok::record(&value, self),
        }
    }

    fn push(&mut self, turn: Turn) {
        self.turns.push_back(turn);
        while self.turns.len() > MAX_TURNS {
            self.turns.pop_front();
            self.first = self.first.saturating_add(1);
        }
        if self.calls.len() > MAX_TURNS.saturating_mul(2) {
            let first = self.first;
            self.calls.retain(|_, index| *index >= first);
        }
    }

    /// Adds a tool call that a later result may complete.
    fn call(&mut self, id: Option<&str>, tool: Tool) {
        let index = self.first.saturating_add(self.turns.len() as u64);
        self.push(Turn::Tool(tool));
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            self.calls.insert(id.to_owned(), index);
        }
    }

    /// Puts `text` in the call `id`; a result without a known call is
    /// dropped.
    fn result(&mut self, id: &str, text: &str, error: bool) {
        let Some(index) = self.calls.remove(id) else {
            return;
        };
        let Some(slot) = index
            .checked_sub(self.first)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| self.turns.get_mut(at))
        else {
            return;
        };
        if let Turn::Tool(tool) = slot {
            tool.result_preview = Some(cap(text, RESULT_BYTES));
            tool.error = error;
        }
    }
}

/// `text` cut to at most `max` bytes on a character boundary, with a mark
/// when cut.
#[must_use]
pub fn cap(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let mut cut = text.get(..end).unwrap_or_default().to_owned();
    cut.push_str("\n… (truncated)");
    cut
}

/// One line of at most [`SUMMARY_CHARS`] characters.
fn summary(text: &str) -> String {
    let line = crate::one_line(text);
    if line.chars().count() <= SUMMARY_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(SUMMARY_CHARS.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Text the user typed; command echoes and injected context start with a
/// `<tag>` and are not shown.
fn typed(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with('<') {
        return None;
    }
    Some(cap(trimmed, MESSAGE_BYTES))
}

/// The prompt inside a `<user_query>` wrapper (Cursor and Grok wrap typed
/// text with timestamps and context); else what [`typed`] accepts.
fn query(text: &str) -> Option<String> {
    if let Some(rest) = text.split_once("<user_query>").map(|(_, rest)| rest) {
        let inner = rest
            .split_once("</user_query>")
            .map_or(rest, |(inner, _)| inner);
        let inner = inner.trim();
        if inner.is_empty() {
            return None;
        }
        return Some(cap(inner, MESSAGE_BYTES));
    }
    typed(text)
}

/// The first string field of a tool input that says what it acts on.
fn input_summary(input: &Value) -> String {
    const KEYS: [&str; 11] = [
        "command",
        "cmd",
        "argv",
        "file_path",
        "path",
        "pattern",
        "glob_pattern",
        "url",
        "query",
        "description",
        "prompt",
    ];
    for key in KEYS {
        match input.get(key) {
            Some(Value::String(text)) if !text.trim().is_empty() => return summary(text),
            Some(Value::Array(parts)) if !parts.is_empty() => {
                let words: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
                return summary(&words.join(" "));
            }
            _ => {}
        }
    }
    String::new()
}

/// A readable form of a tool input.
fn input_preview(input: &Value) -> String {
    let text = match input {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    cap(&text, RESULT_BYTES)
}

/// Text of a result that is a string or a list of `{text}` parts.
fn result_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| match part {
                Value::String(text) => Some(text.as_str()),
                other => other.get("text").and_then(Value::as_str),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
