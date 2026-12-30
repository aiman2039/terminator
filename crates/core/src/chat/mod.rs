//! Native chat (`chat-v1`): the daemon runs `connor acp` in a project folder
//! and keeps the conversation. The GUI long-polls [`ChatState`] and draws
//! it. Connor runs the agent (Claude Code, Codex, OpenCode or an API model)
//! and moves the thread between them. See docs/CHAT.md.

use serde::{Deserialize, Serialize};

pub const CAPABILITY: &str = "chat-v1";
/// The program that runs the agents.
pub const PROGRAM: &str = "connor";
/// The daemon's error for a chat it does not know (it restarted). The GUI
/// opens the chat again when it sees this text.
pub const UNKNOWN_CHAT: &str = "Unknown chat";
/// Longest a state request waits for a newer revision.
pub const MAX_WAIT_MS: u32 = 900;
/// Longest prompt, in bytes.
pub const MAX_PROMPT: usize = 256 * 1024;
/// Longest text of one item, tool input or diff side, in bytes.
pub const MAX_TEXT: usize = 256 * 1024;
/// Item bytes in one [`ChatState`]; the next poll reads the rest. It stays
/// below the IPC frame limit after JSON escapes.
pub const MAX_REPLY: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Open and State answer `Response::Chat`; the others answer `Ok`.
pub enum ChatRequest {
    /// Starts the chat `chat` (the ID of its tab), or returns it when it
    /// runs. `thread` is the Connor thread to go on with.
    Open {
        chat: String,
        project: String,
        #[serde(default)]
        thread: Option<String>,
        /// The user chose to trust the folder: Connor may run its hooks,
        /// checks and MCP servers. For this start only.
        #[serde(default)]
        trust: bool,
    },
    /// What changed after `since`; waits up to `wait_ms` for a change
    /// before it answers `Unchanged`.
    State {
        chat: String,
        since: u64,
        #[serde(default)]
        wait_ms: u32,
    },
    Send {
        chat: String,
        text: String,
    },
    /// Answers a permission request with one of its options; `None` cancels.
    Answer {
        chat: String,
        permission: u64,
        option: Option<String>,
    },
    /// Stops the present reply.
    Cancel {
        chat: String,
    },
    /// Moves the chat to another agent or model.
    Model {
        chat: String,
        value: String,
    },
    /// The tab closed: the chat ends when its reply is complete.
    Close {
        chat: String,
    },
}

impl ChatRequest {
    /// Whether a client may send it again without a second effect.
    #[must_use]
    pub fn read_only(&self) -> bool {
        matches!(self, Self::State { .. })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatStatus {
    #[default]
    Starting,
    Ready,
    Working,
    /// Connor runs no code of this folder until the user trusts it.
    NeedsTrust,
    /// The agent program stopped; `error` says why.
    Failed,
}

impl ChatStatus {
    /// The agent program runs, or is about to.
    #[must_use]
    pub fn live(self) -> bool {
        matches!(self, Self::Starting | Self::Ready | Self::Working)
    }
}

/// One entry of the agent and model list, or one answer to a permission.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    pub id: u64,
    pub title: String,
    /// The exact command or change, when the agent sent it.
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub diffs: Vec<FileDiff>,
    pub options: Vec<PermissionOption>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    /// The answer lets the agent go on.
    pub allow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: String,
    #[serde(default)]
    pub old: Option<String>,
    pub new: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    #[default]
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolItem {
    pub id: String,
    pub title: String,
    pub status: ToolStatus,
    #[serde(default)]
    pub input: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub diffs: Vec<FileDiff>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatItem {
    User(String),
    Agent(String),
    Thought(String),
    Tool(ToolItem),
    Notice { text: String, error: bool },
}

impl ChatItem {
    /// About how many bytes the item takes in a reply.
    #[must_use]
    pub fn size(&self) -> usize {
        let text = match self {
            Self::User(text) | Self::Agent(text) | Self::Thought(text) => text.len(),
            Self::Notice { text, .. } => text.len(),
            Self::Tool(tool) => tool
                .diffs
                .iter()
                .map(|d| {
                    d.path
                        .len()
                        .saturating_add(d.new.len())
                        .saturating_add(d.old.as_ref().map_or(0, String::len))
                })
                .fold(
                    tool.input
                        .len()
                        .saturating_add(tool.output.len())
                        .saturating_add(tool.title.len()),
                    usize::saturating_add,
                ),
        };
        text.saturating_add(64)
    }
}

/// An item that changed, with its place in the conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatEntry {
    pub index: usize,
    pub item: ChatItem,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatState {
    pub chat: String,
    pub project: String,
    /// Changes when the agent program starts again: the viewer drops its
    /// items and takes the new ones.
    pub run: String,
    /// The Connor thread, once it exists.
    #[serde(default)]
    pub thread: Option<String>,
    pub status: ChatStatus,
    #[serde(default)]
    pub error: Option<String>,
    /// The `value` of the present entry of `models`.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub models: Vec<Choice>,
    /// A move to another agent or model is in progress.
    #[serde(default)]
    pub switching: bool,
    #[serde(default)]
    pub permission: Option<Permission>,
    /// The viewer sends this as `since`.
    pub revision: u64,
    /// The items that changed after `since`.
    pub entries: Vec<ChatEntry>,
    /// More changed items wait for the next poll.
    #[serde(default)]
    pub more: bool,
}
