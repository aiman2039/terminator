use super::*;
use crate::app::tests::support::*;
use crate::*;
use std::sync::mpsc;
use terminator_core::chat::{ChatEntry, Choice, Permission, PermissionOption, ToolItem};

struct Fixture {
    app: App,
    ctx: egui::Context,
    _dir: tempfile::TempDir,
    jobs: mpsc::Receiver<Job>,
    chat: String,
}

impl Fixture {
    /// An app with one new chat that the daemon said is ready.
    fn new() -> Self {
        let (mut app, ctx, dir) = fixture();
        app.state_loaded = true;
        app.state.capabilities.push(CAPABILITY.into());
        let (sender, jobs) = mpsc::channel();
        app.jobs = sender.into();
        app.open_new_chat(None);
        drain_updates(&mut app, &ctx);
        let chat = app.chat_tabs().into_iter().next().expect("a chat tab");
        let mut fixture = Self {
            app,
            ctx,
            _dir: dir,
            jobs,
            chat,
        };
        fixture.frame(Vec::new());
        assert!(matches!(
            fixture.requests().as_slice(),
            [ChatRequest::Open {
                trust: false,
                thread: None,
                ..
            }]
        ));
        let open = ChatRequest::Open {
            chat: fixture.chat.clone(),
            project: "a".into(),
            thread: None,
            trust: false,
        };
        fixture.answer(open, Ok(Some(Self::state(1, Vec::new()))));
        fixture.frame(Vec::new());
        fixture
    }

    fn state(revision: u64, items: Vec<ChatItem>) -> ChatState {
        ChatState {
            run: "r".into(),
            thread: Some("t1".into()),
            status: ChatStatus::Ready,
            model: "cli:claude".into(),
            models: vec![Choice {
                value: "cli:claude".into(),
                name: "Claude Code".into(),
            }],
            revision,
            entries: items
                .into_iter()
                .enumerate()
                .map(|(index, item)| ChatEntry { index, item })
                .collect(),
            ..ChatState::default()
        }
    }

    fn answer(&mut self, request: ChatRequest, result: Result<Option<ChatState>, String>) {
        let result = result.map(|s| s.map(|s| Box::new(ChatFrame::new(s))));
        self.app
            .handle_chat(&self.ctx, &self.chat, (request, result));
    }

    fn poll(&mut self, state: ChatState) {
        let request = ChatRequest::State {
            chat: self.chat.clone(),
            since: 0,
            wait_ms: 0,
        };
        self.answer(request, Ok(Some(state)));
    }

    /// Paints the chat; returns the painted texts.
    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(egui::Pos2, String)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let chat = self.chat.clone();
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.chat_view(ui, &chat, ("a", None)));
        });
        output.textures_delta.clear();
        painted_text(&output.shapes)
    }

    fn click(&mut self, label: &str) {
        let texts = self.frame(Vec::new());
        let (at, _) = texts
            .iter()
            .find(|(_, text)| text == label)
            .unwrap_or_else(|| panic!("no {label} in {texts:?}"));
        let at = egui::Rect::from_min_size(*at, egui::vec2(4.0, 4.0)).center();
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.frame(vec![press(at, true)]);
        self.frame(vec![press(at, false)]);
    }

    fn requests(&self) -> Vec<ChatRequest> {
        self.jobs
            .try_iter()
            .filter_map(|job| match job {
                Job::Chat(_, request) => Some(request),
                _ => None,
            })
            .collect()
    }

    fn chat(&mut self) -> &mut Chat {
        self.app.chat.chats.get_mut(&self.chat).expect("the chat")
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
    }
}

fn user(text: &str) -> ChatItem {
    ChatItem::User(text.into())
}

fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn enter(modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// The `+` menu runs while the header holds the workspace.
#[test]
fn new_chat_from_the_tab_strip_menu_keeps_its_tab() {
    let (mut app, ctx, _dir) = fixture();
    app.state_loaded = true;
    app.state.capabilities.push(CAPABILITY.into());
    app.insert("a", Tab::Terminal("one".into()), None);
    let workspace = app.layouts.remove("a").unwrap();
    app.open_new_chat(None);
    app.layouts.insert("a".into(), workspace);
    app.chat_tick(&ctx);
    drain_updates(&mut app, &ctx);
    assert!(matches!(
        app.layouts["a"].active_pane(),
        Some(Tab::Chat { .. })
    ));
    assert_eq!(app.layouts["a"].tabs.len(), 2);
}

#[test]
fn enter_sends_once_and_the_draft_stays_until_the_daemon_took_it() {
    let mut f = Fixture::new();
    f.type_text("hello");
    assert_eq!(f.chat().draft, "hello");
    f.frame(vec![enter(egui::Modifiers::NONE)]);
    f.frame(vec![enter(egui::Modifiers::NONE)]);
    let sent = f.requests();
    let [send @ ChatRequest::Send { text, .. }] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(text, "hello");
    assert_eq!(f.chat().draft, "hello");
    f.answer(send.clone(), Ok(None));
    assert_eq!(f.chat().draft, "");
    // The daemon has news now, so an idle chat reads its state once.
    assert!(f.chat().stale);
}

#[test]
fn a_working_chat_does_not_send_and_shows_stop() {
    let mut f = Fixture::new();
    let mut state = Fixture::state(2, vec![user("q")]);
    state.status = ChatStatus::Working;
    f.poll(state);
    f.type_text("next");
    f.frame(vec![enter(egui::Modifiers::NONE)]);
    assert_eq!(f.requests(), []);
    assert_eq!(f.chat().draft, "next");
    f.click("Stop");
    assert!(matches!(
        f.requests().as_slice(),
        [ChatRequest::Cancel { .. }]
    ));
}

#[test]
fn the_layout_keeps_the_thread_and_the_first_message_as_title() {
    let mut f = Fixture::new();
    f.poll(Fixture::state(
        2,
        vec![user("Fix the login\nplease"), ChatItem::Agent("ok".into())],
    ));
    let pane = f.app.layouts["a"].active_pane().cloned();
    let Some(Tab::Chat { thread, title, .. }) = pane else {
        panic!("{pane:?}")
    };
    assert_eq!(thread.as_deref(), Some("t1"));
    assert_eq!(title, "Fix the login");
    let saved = &f.app.preferences.chat_history["a"][0];
    assert_eq!(saved.0, "t1");
    assert_eq!(saved.1, title);
    assert_eq!(f.app.preferences.chat_history.len(), 1);
}

#[test]
fn news_replaces_only_its_item_and_a_new_run_replaces_all() {
    let mut f = Fixture::new();
    f.poll(Fixture::state(
        2,
        vec![user("q"), ChatItem::Agent("a".into())],
    ));
    let mut next = Fixture::state(3, Vec::new());
    next.entries.push(ChatEntry {
        index: 1,
        item: ChatItem::Agent("ab".into()),
    });
    f.poll(next);
    assert_eq!(f.chat().items.len(), 2);
    assert_eq!(f.chat().items[1].item(), &ChatItem::Agent("ab".into()));
    let mut other = Fixture::state(9, vec![user("z")]);
    other.run = "r2".into();
    f.poll(other);
    assert_eq!(f.chat().items.len(), 1);
}

#[test]
fn a_restarted_daemon_opens_the_thread_again_and_sends_nothing() {
    let mut f = Fixture::new();
    f.chat().draft = "keep me".into();
    let send = ChatRequest::Send {
        chat: f.chat.clone(),
        text: "keep me".into(),
    };
    f.answer(send, Err(format!("{UNKNOWN_CHAT}: x")));
    f.frame(Vec::new());
    let sent = f.requests();
    assert!(
        matches!(sent.as_slice(), [ChatRequest::Open { thread: Some(t), .. }] if t == "t1"),
        "{sent:?}"
    );
    assert_eq!(f.chat().draft, "keep me");
}

#[test]
fn a_permission_shows_its_command_and_answers_only_on_a_click() {
    let mut f = Fixture::new();
    let mut state = Fixture::state(4, vec![user("q")]);
    state.status = ChatStatus::Working;
    state.permission = Some(Permission {
        id: 4,
        title: "Run a command".into(),
        detail: "rm old.txt".into(),
        diffs: Vec::new(),
        options: vec![
            PermissionOption {
                id: "yes".into(),
                name: "Allow once".into(),
                allow: true,
            },
            PermissionOption {
                id: "no".into(),
                name: "Reject".into(),
                allow: false,
            },
        ],
    });
    f.poll(state);
    let texts = f.frame(vec![enter(egui::Modifiers::NONE)]);
    assert!(texts.iter().any(|(_, t)| t == "rm old.txt"), "{texts:?}");
    assert_eq!(f.requests(), []);
    let chat = f.chat.clone();
    assert!(f.app.chat_title(&chat, "x").starts_with('●'));
    f.click("Reject");
    let sent = f.requests();
    assert!(
        matches!(sent.as_slice(), [ChatRequest::Answer { permission: 4, option: Some(o), .. }] if o == "no"),
        "{sent:?}"
    );
    assert!(f.chat().permission().is_none());
}

#[test]
fn an_untrusted_folder_starts_only_after_the_click() {
    let mut f = Fixture::new();
    let mut state = Fixture::state(5, Vec::new());
    state.status = ChatStatus::NeedsTrust;
    f.poll(state);
    f.frame(Vec::new());
    assert_eq!(f.requests(), []);
    f.click("Trust and start");
    assert!(matches!(
        f.requests().as_slice(),
        [ChatRequest::Open { trust: true, .. }]
    ));
}

#[test]
fn reader_waits_for_the_last_page_before_selecting_a_reply() {
    let mut f = Fixture::new();
    f.app.start_reader(&f.chat, false);
    for (status, more) in [(ChatStatus::Starting, false), (ChatStatus::Ready, true)] {
        let mut page = Fixture::state(2, vec![ChatItem::Agent("Earlier".into())]);
        page.status = status;
        page.more = more;
        f.poll(page);
        assert!(
            f.frame(Vec::new())
                .iter()
                .any(|(_, s)| s == "Loading conversation…")
        );
    }
    f.poll(Fixture::state(
        3,
        vec![
            ChatItem::Agent("Earlier".into()),
            ChatItem::Agent("Latest".into()),
        ],
    ));
    assert!(f.frame(Vec::new()).iter().any(|(_, s)| s == "Latest"));
}

#[test]
fn reader_shortcut_uses_the_floating_chat_over_the_main_chat() {
    let mut f = Fixture::new();
    f.app.float_focus = Some(Tab::Chat {
        id: "floating".into(),
        project: "a".into(),
        thread: None,
        title: String::new(),
    });
    f.app.toggle_reader();
    let mut shown = false;
    let mut output = f.ctx.run_ui(Default::default(), |ui| {
        shown = f.app.reader_body(ui, "floating", false)
    });
    output.textures_delta.clear();
    assert!(shown);
}

#[test]
fn reader_skips_the_active_reply_and_escape_keeps_the_draft() {
    let mut f = Fixture::new();
    f.type_text("draft");
    let mut state = Fixture::state(
        2,
        vec![
            user("one"),
            ChatItem::Agent("Finished".into()),
            user("two"),
            ChatItem::Agent("Partial".into()),
        ],
    );
    state.status = ChatStatus::Working;
    f.poll(state);
    f.app.start_reader(&f.chat, false);
    let text = f.frame(Vec::new());
    assert!(text.iter().any(|(_, s)| s == "Finished"));
    assert!(!text.iter().any(|(_, s)| s == "Partial"));
    f.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert_eq!(f.chat().draft, "draft");
    assert!(f.frame(Vec::new()).iter().any(|(_, s)| s == "Stop"));
    assert!(
        f.requests().is_empty(),
        "Reader must never submit a message"
    );
}

#[test]
fn history_focus_selects_the_chat_in_a_shared_leaf_once() {
    let mut f = Fixture::new();
    let tab = f.app.layouts["a"].active_pane().unwrap().clone();
    assert_eq!(f.app.chat_panes().count(), 1);
    let workspace = f.app.layouts.get_mut("a").unwrap();
    workspace.push_to_focused_leaf(Tab::Terminal("other".into()));
    assert_ne!(workspace.active_pane(), Some(&tab));
    f.app.focus_sidebar_tab(&f.ctx, "a", &tab);
    assert_eq!(f.app.layouts["a"].active_pane(), Some(&tab));
}

#[test]
fn closing_during_first_send_records_the_accepted_thread() {
    let mut f = Fixture::new();
    f.type_text("Keep this");
    f.frame(vec![enter(egui::Modifiers::NONE)]);
    let send = f.requests().pop().unwrap();
    f.app
        .layouts
        .get_mut("a")
        .unwrap()
        .remove_key(&format!("chat:{}", f.chat));
    f.app.chat_tick(&f.ctx);
    f.answer(send, Ok(None));
    f.app.chat_tick(&f.ctx);
    let entry = &f.app.preferences.chat_history["a"][0];
    assert_eq!(entry.0, "t1");
    assert_eq!(entry.1, "Keep this");
    assert!(f.app.chat.chats.is_empty());
}

#[test]
fn trusting_a_folder_is_remembered_for_later_starts() {
    let mut f = Fixture::new();
    let mut state = Fixture::state(5, Vec::new());
    state.status = ChatStatus::NeedsTrust;
    f.poll(state);
    f.frame(Vec::new());
    f.click("Trust and start");
    assert!(matches!(
        f.requests().as_slice(),
        [ChatRequest::Open { trust: true, .. }]
    ));
    assert_eq!(
        f.app.preferences.lsp_trust.get(Path::new("/a")),
        Some(&true)
    );
    // The tab opens again later: the folder stays trusted.
    f.app.chat.chats.clear();
    f.frame(Vec::new());
    assert!(matches!(
        f.requests().as_slice(),
        [ChatRequest::Open { trust: true, .. }]
    ));
}

#[test]
fn a_closed_tab_closes_its_chat_in_the_daemon() {
    let mut f = Fixture::new();
    let ctx = f.ctx.clone();
    f.app.chat_tick(&ctx);
    assert!(f.requests().is_empty(), "an idle chat is not polled");
    let key = format!("chat:{}", f.chat);
    f.app.layouts.get_mut("a").unwrap().remove_key(&key);
    f.app.chat_tick(&ctx);
    assert!(matches!(
        f.requests().as_slice(),
        [ChatRequest::Close { .. }]
    ));
    assert!(f.app.chat.chats.is_empty());
}

#[test]
fn a_file_change_becomes_a_patch() {
    let shown = items::Shown::new(ChatItem::Tool(ToolItem {
        diffs: vec![FileDiff {
            path: "a.txt".into(),
            old: Some("one\ntwo\n".into()),
            new: "one\nthree\n".into(),
        }],
        ..ToolItem::default()
    }));
    let text = &shown.patches()[0].unified;
    assert!(text.contains("-two\n+three\n"), "{text}");
}
