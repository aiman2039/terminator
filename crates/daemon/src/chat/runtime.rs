//! One chat: the conversation and the protocol with `connor acp`. No
//! process and no thread here: lines come in through [`Runtime::receive`]
//! and go out through the sender of [`Runtime::connect`].

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use terminator_core::chat::{
    ChatEntry, ChatItem, ChatState, ChatStatus, Choice, MAX_PROMPT, MAX_REPLY, Permission, ToolItem,
};

use super::parse;

/// What a request of ours waits for.
#[derive(Clone, Copy, Debug)]
enum Pending {
    Initialize,
    Open,
    Prompt,
    Model,
}

struct Slot {
    item: ChatItem,
    revision: u64,
}

pub(crate) struct Runtime {
    pub(super) chat: String,
    pub(super) project: String,
    pub(super) folder: PathBuf,
    pub(super) trust: bool,
    run: String,
    pub(super) thread: Option<String>,
    pub(super) status: ChatStatus,
    error: Option<String>,
    model: String,
    models: Vec<Choice>,
    items: Vec<Slot>,
    /// Requests of the agent that wait for the user, with their JSON-RPC ID.
    permissions: VecDeque<(Value, Permission)>,
    pub(super) revision: u64,
    /// Lines for the agent. Dropping it closes the agent's stdin, and the
    /// agent then ends.
    outbox: Option<Sender<String>>,
    last_id: u64,
    pending: HashMap<u64, Pending>,
    /// The message that the last text belongs to, when the agent says it.
    message: Option<String>,
    closing: bool,
}

pub(super) struct NewRuntime {
    pub(super) chat: String,
    pub(super) project: String,
    pub(super) folder: PathBuf,
    pub(super) thread: Option<String>,
    pub(super) trust: bool,
    /// The last revision of the chat before this run.
    pub(super) revision: u64,
}

impl Runtime {
    pub(super) fn new(new: NewRuntime) -> Self {
        Self {
            chat: new.chat,
            project: new.project,
            folder: new.folder,
            trust: new.trust,
            run: terminator_core::id(),
            thread: new.thread,
            status: ChatStatus::Starting,
            error: None,
            model: String::new(),
            models: Vec::new(),
            items: Vec::new(),
            permissions: VecDeque::new(),
            revision: new.revision.saturating_add(1),
            outbox: None,
            last_id: 0,
            pending: HashMap::new(),
            message: None,
            closing: false,
        }
    }

    /// The agent program runs: say hello.
    pub(super) fn connect(&mut self, outbox: Sender<String>) {
        self.outbox = Some(outbox);
        self.request(
            Pending::Initialize,
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {"name": "terminator", "version": env!("CARGO_PKG_VERSION")},
            }),
        );
    }

    fn write(&self, message: &Value) {
        if let Some(outbox) = &self.outbox {
            // A dead agent is reported by its reader.
            let _ = outbox.send(message.to_string());
        }
    }

    fn request(&mut self, pending: Pending, method: &str, params: Value) {
        self.last_id = self.last_id.saturating_add(1);
        self.pending.insert(self.last_id, pending);
        self.write(&json!({
            "jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params,
        }));
    }

    fn touch(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    fn push(&mut self, item: ChatItem) {
        self.touch();
        self.items.push(Slot {
            item,
            revision: self.revision,
        });
    }

    fn notice(&mut self, text: String, error: bool) {
        self.push(ChatItem::Notice { text, error });
    }

    fn switching(&self) -> bool {
        self.pending.values().any(|p| matches!(p, Pending::Model))
    }

    // ---- What the user does.

    pub(super) fn send(&mut self, text: String) -> Result<()> {
        ensure!(text.len() <= MAX_PROMPT, "The message is too long");
        ensure!(!text.trim().is_empty(), "The message is empty");
        ensure!(
            self.status == ChatStatus::Ready && !self.switching(),
            "Wait until the agent is ready"
        );
        self.closing = false;
        self.message = None;
        self.status = ChatStatus::Working;
        let params = json!({
            "sessionId": self.thread, "prompt": [{"type": "text", "text": text}],
        });
        self.push(ChatItem::User(text));
        self.request(Pending::Prompt, "session/prompt", params);
        Ok(())
    }

    pub(super) fn select_model(&mut self, value: &str) -> Result<()> {
        ensure!(
            self.status == ChatStatus::Ready && !self.switching(),
            "Wait until the agent is ready"
        );
        ensure!(
            self.models.iter().any(|m| m.value == value),
            "Unknown agent or model"
        );
        if value == self.model {
            return Ok(());
        }
        self.request(
            Pending::Model,
            "session/set_config_option",
            json!({"sessionId": self.thread, "configId": "model", "value": value}),
        );
        self.touch();
        Ok(())
    }

    pub(super) fn answer(&mut self, permission: u64, option: Option<&str>) -> Result<()> {
        let first = self.permissions.front().map(|(_, p)| p);
        ensure!(
            first.is_some_and(|p| p.id == permission
                && option.is_none_or(|o| p.options.iter().any(|known| known.id == o))),
            "The agent no longer waits for this answer"
        );
        if let Some((id, _)) = self.permissions.pop_front() {
            self.reply_permission(&id, option);
        }
        self.touch();
        Ok(())
    }

    fn reply_permission(&self, id: &Value, option: Option<&str>) {
        let outcome = option.map_or_else(
            || json!({"outcome": "cancelled"}),
            |o| json!({"outcome": "selected", "optionId": o}),
        );
        self.write(&json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}));
    }

    pub(super) fn cancel(&mut self) {
        if self.status != ChatStatus::Working {
            return;
        }
        self.write(&json!({
            "jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": self.thread},
        }));
        self.cancel_permissions();
    }

    fn cancel_permissions(&mut self) {
        while let Some((id, _)) = self.permissions.pop_front() {
            self.reply_permission(&id, None);
            self.touch();
        }
    }

    /// The tab closed. A reply in progress goes on to its end, but nobody
    /// can answer a permission any more.
    pub(super) fn close(&mut self) {
        self.closing = true;
        self.cancel_permissions();
        self.close_when_idle();
    }

    /// A viewer opened the chat again.
    pub(super) fn keep(&mut self) {
        self.closing = false;
    }

    fn close_when_idle(&mut self) {
        if self.closing && self.status != ChatStatus::Working {
            self.outbox = None;
        }
    }

    pub(super) fn stopping(&self) -> bool {
        self.outbox.is_none()
    }

    /// The tab closed and the agent ended.
    pub(super) fn closed(&self) -> bool {
        self.closing && !self.status.live()
    }

    /// A chat that a viewer can go on with.
    pub(super) fn usable(&self) -> bool {
        self.status.live() && !(self.closing && self.stopping())
    }

    // ---- What the agent says.

    pub(super) fn receive(&mut self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let method = message.get("method").and_then(Value::as_str);
        match (method, message.get("id")) {
            (Some("session/update"), None) => {
                if let Some(update) = message.pointer("/params/update") {
                    self.update(update);
                }
            }
            (Some("session/request_permission"), Some(id)) => {
                self.ask(id.clone(), message.get("params").unwrap_or(&Value::Null));
            }
            (Some(_), Some(id)) => self.write(&json!({
                "jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": "Method not found"},
            })),
            (None, Some(id)) => {
                let pending = id.as_u64().and_then(|id| self.pending.remove(&id));
                if let Some(pending) = pending {
                    let result = message.get("error").map_or_else(
                        || Ok(message.get("result").unwrap_or(&Value::Null)),
                        |e| Err(parse::error(e)),
                    );
                    self.response(pending, result);
                }
            }
            _ => {}
        }
    }

    fn response(&mut self, pending: Pending, result: Result<&Value, String>) {
        self.touch();
        match (pending, result) {
            (Pending::Initialize, Ok(_)) => self.open_session(),
            (Pending::Open, Ok(result)) => {
                if let Some(id) = result.get("sessionId").and_then(Value::as_str) {
                    self.thread = Some(id.to_owned());
                }
                self.set_models(result);
                self.status = ChatStatus::Ready;
                self.message = None;
            }
            (Pending::Initialize | Pending::Open, Err(error)) => {
                self.status = if error.contains("not trusted") {
                    ChatStatus::NeedsTrust
                } else {
                    ChatStatus::Failed
                };
                self.error = Some(error);
                self.outbox = None;
            }
            (Pending::Prompt, result) => self.prompt_ended(result),
            (Pending::Model, Ok(result)) => self.set_models(result),
            (Pending::Model, Err(error)) => self.notice(error, true),
        }
        self.close_when_idle();
    }

    fn open_session(&mut self) {
        let mut params = json!({"cwd": self.folder, "mcpServers": []});
        let method = match &self.thread {
            Some(thread) => {
                if let Some(map) = params.as_object_mut() {
                    map.insert("sessionId".into(), json!(thread));
                }
                "session/load"
            }
            None => "session/new",
        };
        self.request(Pending::Open, method, params);
    }

    fn set_models(&mut self, value: &Value) {
        if let Some((model, models)) = parse::models(value) {
            self.model = model;
            self.models = models;
        }
    }

    fn prompt_ended(&mut self, result: Result<&Value, String>) {
        self.status = ChatStatus::Ready;
        self.message = None;
        self.cancel_permissions();
        match result {
            Ok(result) => match result.get("stopReason").and_then(Value::as_str) {
                Some("cancelled") => self.notice("Stopped".into(), false),
                Some("max_tokens") => {
                    self.notice("The reply reached the token limit".into(), false);
                }
                Some("max_turn_requests") => {
                    self.notice("The reply reached the step limit".into(), false);
                }
                Some("refusal") => self.notice("The model refused to go on".into(), false),
                _ => {}
            },
            Err(error) => self.notice(error, true),
        }
    }

    fn ask(&mut self, id: Value, params: &Value) {
        if self.closing {
            self.reply_permission(&id, None);
            return;
        }
        self.touch();
        let permission = parse::permission(self.revision, params);
        self.permissions.push_back((id, permission));
    }

    fn update(&mut self, update: &Value) {
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "tool_call" | "tool_call_update" => self.tool(update),
            "config_option_update" => {
                self.set_models(update);
                self.touch();
            }
            _ => {
                if let Some(item) = parse::chunk(kind, update) {
                    self.text(item, update.get("messageId").and_then(Value::as_str));
                }
            }
        }
    }

    /// Adds a piece to the last item when both are of the same message.
    fn text(&mut self, item: ChatItem, message: Option<&str>) {
        let same = self.message.as_deref() == message;
        self.message = message.map(ToOwned::to_owned);
        self.touch();
        let revision = self.revision;
        if same && let Some(last) = self.items.last_mut() {
            let joined = match (&mut last.item, &item) {
                (ChatItem::User(text), ChatItem::User(more))
                | (ChatItem::Agent(text), ChatItem::Agent(more))
                | (ChatItem::Thought(text), ChatItem::Thought(more)) => {
                    parse::append(text, more);
                    true
                }
                _ => false,
            };
            if joined {
                last.revision = revision;
                return;
            }
        }
        self.push(item);
    }

    fn tool(&mut self, update: &Value) {
        let id = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        self.touch();
        let revision = self.revision;
        let known = self.items.iter_mut().rev().find_map(|slot| {
            if let ChatItem::Tool(tool) = &mut slot.item
                && tool.id == id
            {
                slot.revision = revision;
                return Some(tool);
            }
            None
        });
        if let Some(tool) = known {
            parse::tool(tool, update);
            return;
        }
        let mut tool = ToolItem {
            id: id.to_owned(),
            ..ToolItem::default()
        };
        parse::tool(&mut tool, update);
        self.push(ChatItem::Tool(tool));
    }

    /// The agent program ended; `reason` is what it wrote last.
    pub(super) fn ended(&mut self, reason: String) {
        self.touch();
        self.outbox = None;
        self.pending.clear();
        self.permissions.clear();
        if self.status.live() {
            self.status = ChatStatus::Failed;
            self.error = Some(reason);
        }
        if self.closing {
            self.items.clear();
        }
    }

    // ---- What the viewer reads.

    /// The state with the items that changed after `since`, oldest change
    /// first, up to [`MAX_REPLY`] bytes.
    pub(super) fn snapshot(&self, since: u64) -> ChatState {
        let mut changed: Vec<(usize, &Slot)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.revision > since)
            .collect();
        changed.sort_by_key(|(_, slot)| slot.revision);
        let mut entries = Vec::new();
        let mut size = 0usize;
        let mut revision = self.revision;
        let mut more = false;
        let mut last = since;
        for (index, slot) in changed {
            size = size.saturating_add(slot.item.size());
            if size > MAX_REPLY && !entries.is_empty() {
                revision = last;
                more = true;
                break;
            }
            last = slot.revision;
            entries.push(ChatEntry {
                index,
                item: slot.item.clone(),
            });
        }
        ChatState {
            chat: self.chat.clone(),
            project: self.project.clone(),
            run: self.run.clone(),
            thread: self.thread.clone(),
            status: self.status,
            error: self.error.clone(),
            model: self.model.clone(),
            models: self.models.clone(),
            switching: self.switching(),
            permission: self.permissions.front().map(|(_, p)| p.clone()),
            revision,
            entries,
            more,
        }
    }
}
