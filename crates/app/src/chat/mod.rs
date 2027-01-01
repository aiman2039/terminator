//! Native chat (`chat-v1`): a tab that draws a conversation with an agent
//! as messages, not as a terminal. The daemon owns the chat and runs it
//! through Connor; this module reads its state, keeps a draft per tab, and
//! sends only on Enter or a click. See docs/CHAT.md.

mod history;
mod items;
mod reader;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_commonmark::CommonMarkCache;
use terminator_core::chat::{
    CAPABILITY, ChatItem, ChatRequest, ChatState, ChatStatus, FileDiff, UNKNOWN_CHAT,
};
use terminator_core::id;

use crate::{App, Job, Tab, Update};

/// Longest one state poll waits in the daemon for a change.
const WAIT_MS: u32 = 900;
/// Wait after a failed poll before the next one.
const ERROR_BACKOFF: Duration = Duration::from_secs(2);
/// Repaint interval while a chat is polled, so the ticks keep running.
const TICK: Duration = Duration::from_millis(250);
/// Characters of the first message in the tab title.
const TITLE_CHARS: usize = 32;
/// A slower diff becomes a coarser one.
const DIFF_TIMEOUT: Duration = Duration::from_millis(200);

/// A file change as the text of a patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Patch {
    path: String,
    unified: String,
}

impl Patch {
    fn new(diff: &FileDiff) -> Self {
        let old = diff.old.as_deref().unwrap_or_default();
        let unified = similar::TextDiff::configure()
            .timeout(DIFF_TIMEOUT)
            .diff_lines(old, &diff.new)
            .unified_diff()
            .context_radius(3)
            .to_string();
        Self {
            path: diff.path.clone(),
            unified,
        }
    }
}

/// A state with its patches, made off the GUI thread.
#[derive(Debug)]
pub(crate) struct ChatFrame {
    state: ChatState,
    items: Vec<(usize, items::Shown)>,
    asked: Vec<Patch>,
}

impl ChatFrame {
    pub(crate) fn new(mut state: ChatState) -> Self {
        let items = std::mem::take(&mut state.entries)
            .into_iter()
            .map(|entry| (entry.index, items::Shown::new(entry.item)))
            .collect();
        let asked = state
            .permission
            .iter()
            .flat_map(|p| p.diffs.iter().map(Patch::new))
            .collect();
        Self {
            state,
            items,
            asked,
        }
    }
}

/// The chats this GUI shows, by the ID of their tab.
#[derive(Default)]
pub(crate) struct ChatGui {
    chats: HashMap<String, Chat>,
    search: String,
    pub(crate) focus_tab: Option<String>,
    pub(crate) reader: reader::Reader,
}

#[derive(Default)]
struct Chat {
    project: String,
    thread: Option<String>,
    state: Option<ChatState>,
    items: Vec<items::Shown>,
    asked: Vec<Patch>,
    /// The first message, short.
    title: String,
    /// An open or state request is under way.
    fetching: bool,
    /// The daemon knows the chat.
    opened: bool,
    /// Read the state once, also when the chat is idle.
    stale: bool,
    wait_until: Option<Instant>,
    error: Option<String>,
    draft: String,
    /// The draft is on its way to the daemon.
    sending: bool,
    /// The permission that the user answered already.
    answered: Option<u64>,
    /// Put the caret in the message field.
    focus: bool,
    cache: CommonMarkCache,
}

impl Chat {
    fn status(&self) -> ChatStatus {
        self.state
            .as_ref()
            .map_or(ChatStatus::Starting, |s| s.status)
    }

    /// The daemon may have news without a request of ours.
    fn active(&self) -> bool {
        self.stale
            || self.state.as_ref().is_none_or(|s| {
                s.more
                    || s.switching
                    || matches!(s.status, ChatStatus::Starting | ChatStatus::Working)
            })
    }

    /// The permission that waits for the user.
    fn permission(&self) -> Option<&terminator_core::chat::Permission> {
        self.state
            .as_ref()
            .and_then(|s| s.permission.as_ref())
            .filter(|p| self.answered != Some(p.id))
    }

    fn apply(&mut self, frame: ChatFrame) {
        let ChatFrame {
            state,
            items,
            asked,
        } = frame;
        if self.state.as_ref().is_none_or(|s| s.run != state.run) {
            self.items.clear();
        }
        for (index, item) in items {
            if let Some(slot) = self.items.get_mut(index) {
                *slot = item;
            } else {
                // Parts of a long chat can come out of order; a later part
                // of the same read fills the gap.
                self.items
                    .resize_with(index, || items::Shown::new(ChatItem::Agent(String::new())));
                self.items.push(item);
            }
        }
        self.asked = asked;
        if self.title.is_empty() {
            self.title = self
                .items
                .iter()
                .find_map(items::Shown::title)
                .unwrap_or_default();
        }
        self.thread.clone_from(&state.thread);
        self.error = None;
        self.state = Some(state);
    }

    /// The daemon does not know the chat (any more): open it again.
    fn forget(&mut self) {
        self.opened = false;
        self.state = None;
        self.wait_until = None;
    }
}

/// The start of a message as a tab title.
fn short_title(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    let mut title: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        title.push('…');
    }
    title
}

impl App {
    fn chat_supported(&self) -> bool {
        self.state_loaded && self.state.capabilities.iter().any(|c| c == CAPABILITY)
    }

    /// Whether the selected project can have a chat: Connor runs on this
    /// computer.
    pub(crate) fn can_chat(&self) -> bool {
        self.chat_supported()
            && self.selected_project().is_some()
            && self.selected_remote_project().is_none()
    }

    pub(crate) fn open_new_chat(&mut self, split: Option<&str>) {
        self.open_thread(split, None, String::new());
    }
    fn open_thread(&mut self, split: Option<&str>, thread: Option<String>, title: String) {
        if !self.can_chat() {
            self.info = Some(if self.selected_remote_project().is_some() {
                "Chat works in a project on this computer, not over SSH.".into()
            } else {
                "Open a project to start a chat.".into()
            });
            return;
        }
        self.hide_center_overlay();
        let Some(project) = self.selected.clone() else {
            return;
        };
        let origin = self
            .active_session
            .as_ref()
            .map(|sid| Tab::Terminal(sid.clone()));
        let after = self.editor_target(&project, origin.as_ref(), split);
        let tab = Tab::Chat {
            id: id(),
            project: project.clone(),
            thread,
            title,
        };
        // Queued: the `+` menu paints while the workspace is out of
        // `layouts`, and a tab placed now would be lost when it goes back.
        let _ = self
            .update_tx
            .send(Update::OpenDocument(project, tab, after));
    }

    /// The tab title; a dot shows that the agent waits for an answer.
    pub(crate) fn chat_title(&self, chat: &str, saved: &str) -> String {
        let name = if saved.is_empty() { "Chat" } else { saved };
        let waits = self
            .chat
            .chats
            .get(chat)
            .is_some_and(|c| c.permission().is_some());
        if waits {
            format!("● {name}")
        } else {
            name.to_owned()
        }
    }

    fn send_chat(&self, chat: &str, request: ChatRequest) -> bool {
        self.jobs.send(Job::Chat(chat.to_owned(), request)).is_ok()
    }

    /// The chat of a tab that is on screen; starts it on the first look.
    fn shown_chat(&mut self, chat: &str, (project, thread): (&str, Option<&str>)) -> &mut Chat {
        self.chat
            .chats
            .entry(chat.to_owned())
            .or_insert_with(|| Chat {
                project: project.to_owned(),
                thread: thread.map(ToOwned::to_owned),
                // A new chat is ready to type in.
                focus: thread.is_none(),
                ..Chat::default()
            })
    }

    /// Starts the chat, or a new run of it with its saved conversation.
    fn start_chat(&mut self, id: &str, trust: bool) {
        let Some(project) = self.chat.chats.get(id).map(|c| c.project.clone()) else {
            return;
        };
        let trust = self.chat_trust(&project, trust);
        let Some(chat) = self.chat.chats.get_mut(id) else {
            return;
        };
        chat.fetching = true;
        chat.opened = true;
        chat.error = None;
        let request = ChatRequest::Open {
            chat: id.to_owned(),
            project: chat.project.clone(),
            thread: chat.thread.clone(),
            trust,
        };
        self.send_chat(id, request);
    }

    /// Whether a chat may start trusted in `project`'s folder. A click that
    /// trusts it is kept in Terminator's own project trust answers, so later
    /// runs and Try again do not ask again.
    fn chat_trust(&mut self, project: &str, trust: bool) -> bool {
        let folder = self
            .state
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| p.path.clone());
        let Some(folder) = folder else {
            return trust;
        };
        if trust {
            self.answer_task_trust(&folder, true);
            return true;
        }
        self.preferences.lsp_trust.get(&folder) == Some(&true)
    }

    /// Per frame: ends the chats whose tab closed, and keeps one state poll
    /// in flight for every chat that may change.
    pub(crate) fn chat_tick(&mut self, ctx: &egui::Context) {
        self.prune_reader();
        if self.chat.chats.is_empty() {
            return;
        }
        let open = self.chat_tabs();
        let closed: Vec<String> = self
            .chat
            .chats
            .iter()
            .filter_map(|(id, chat)| (!chat.sending && !open.contains(id)).then_some(id))
            .cloned()
            .collect();
        for id in closed {
            if self.chat.chats.remove(&id).is_some_and(|c| c.opened) {
                let request = ChatRequest::Close { chat: id.clone() };
                self.send_chat(&id, request);
            }
        }
        let now = Instant::now();
        let mut polling = false;
        let mut polls = Vec::new();
        for (id, chat) in &mut self.chat.chats {
            if !chat.opened || !chat.active() {
                continue;
            }
            polling = true;
            if chat.fetching || chat.wait_until.is_some_and(|t| now < t) {
                continue;
            }
            chat.fetching = true;
            // News that comes after this request needs one more poll.
            chat.stale = false;
            polls.push(ChatRequest::State {
                chat: id.clone(),
                since: chat.state.as_ref().map_or(0, |s| s.revision),
                wait_ms: WAIT_MS,
            });
        }
        for request in polls {
            if let ChatRequest::State { chat, .. } = &request {
                self.send_chat(&chat.clone(), request);
            }
        }
        if polling {
            ctx.request_repaint_after(TICK);
        }
    }

    /// The IDs of all chat tabs, docked and floating.
    fn chat_tabs(&self) -> HashSet<String> {
        self.chat_panes()
            .filter_map(|pane| match pane {
                Tab::Chat { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }
    fn chat_panes(&self) -> impl Iterator<Item = &Tab> {
        let docked = self.layouts.values().flat_map(|workspace| {
            workspace.tabs.iter().flat_map(|tab| {
                tab.layout
                    .iter_all_tabs()
                    .map(|(_, pane)| pane)
                    .chain(tab.primary.as_ref())
            })
        });
        let floating = self
            .floating
            .iter()
            .filter_map(|window| window.dock.as_ref())
            .flat_map(|dock| dock.iter_all_tabs().map(|(_, pane)| pane));
        let mut seen = HashSet::new();
        docked
            .chain(floating)
            .filter(move |pane| matches!(pane, Tab::Chat{id,..} if seen.insert(id.as_str())))
    }

    pub(crate) fn handle_chat(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        (request, result): (ChatRequest, Result<Option<Box<ChatFrame>>, String>),
    ) {
        let Some(chat) = self.chat.chats.get_mut(id) else {
            return;
        };
        let reads = matches!(
            request,
            ChatRequest::Open { .. } | ChatRequest::State { .. }
        );
        if reads {
            chat.fetching = false;
        } else {
            chat.stale = true;
        }
        let sent = matches!(request, ChatRequest::Send { .. });
        if sent {
            chat.sending = false;
        }
        match result {
            Ok(Some(frame)) => {
                chat.apply(*frame);
                let (thread, title) = (chat.thread.clone(), chat.title.clone());
                if let Some(thread) = thread {
                    self.save_chat(id, &thread, &title);
                }
            }
            Ok(None) => {
                if let ChatRequest::Send { text, .. } = &request {
                    if chat.title.is_empty() {
                        chat.title = short_title(text);
                    }
                    chat.draft.clear();
                    if let Some(thread) = chat.thread.clone() {
                        let title = chat.title.clone();
                        self.save_chat(id, &thread, &title);
                        self.remember_thread(id, (&thread, &title), true);
                    }
                }
            }
            Err(error) => {
                if matches!(request, ChatRequest::Answer { .. }) {
                    chat.answered = None;
                }
                if error.contains(UNKNOWN_CHAT) {
                    chat.forget();
                    // The draft stays: only the user sends it.
                    chat.error = sent.then(|| {
                        "The session service restarted. Send the message again.".to_owned()
                    });
                } else {
                    chat.stale = true;
                    chat.error = Some(error);
                    chat.wait_until = Instant::now().checked_add(ERROR_BACKOFF);
                }
                if matches!(request, ChatRequest::Open { .. }) && chat.state.is_none() {
                    chat.state = Some(ChatState {
                        status: ChatStatus::Failed,
                        ..ChatState::default()
                    });
                }
            }
        }
        ctx.request_repaint();
    }

    /// Keeps the conversation and its title in the layout.
    fn save_chat(&mut self, id: &str, thread: &str, title: &str) {
        self.remember_thread(id, (thread, title), false);
        let key = format!("chat:{id}");
        for workspace in self.layouts.values_mut() {
            workspace.update_chat(&key, thread, title);
        }
        for dock in self.floating.iter_mut().filter_map(|w| w.dock.as_mut()) {
            for (_, pane) in dock.iter_all_tabs_mut() {
                pane.update_chat(&key, thread, title);
            }
        }
    }
}
