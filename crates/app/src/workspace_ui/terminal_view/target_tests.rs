// The tests run `/bin/sh` in a real PTY.
#![cfg(unix)]
use super::*;
use crate::app::tests::support::session_fixture;
use std::sync::mpsc::{self, Receiver};

const SID: &str = "target-shell";
const ON_LINK: egui::Pos2 = egui::pos2(60.0, 8.0);

/// One terminal pane that shows `text` in its first row.
struct Pane {
    app: App,
    ctx: egui::Context,
    session: Session,
    jobs: Receiver<Job>,
    modifiers: egui::Modifiers,
    _dir: tempfile::TempDir,
}

impl Pane {
    fn new(text: &str, mouse_mode: bool) -> Self {
        Self::new_with_mode(text, if mouse_mode { "\\033[?1000h" } else { "" })
    }

    #[cfg(target_os = "linux")]
    fn new_tracking_drag(text: &str) -> Self {
        Self::new_with_mode(text, "\\033[?1002h")
    }

    fn new_with_mode(text: &str, mode: &str) -> Self {
        let (mut app, ctx, dir) = crate::app::fixture();
        let session = session_fixture(SID, SessionKind::Shell);
        let mut state = app.state.clone();
        state.sessions = vec![session.clone()];
        state.revision = state.revision.saturating_add(1);
        app.apply_state(state);
        let (sender, jobs) = mpsc::channel();
        app.jobs = sender.into();
        let backend = egui_term::TerminalBackend::new(
            902,
            ctx.clone(),
            app.pty_tx.clone(),
            egui_term::BackendSettings {
                shell: "/bin/sh".into(),
                args: vec!["-c".into(), format!("printf '{mode}{text}'; sleep 30")],
                ..Default::default()
            },
        )
        .unwrap();
        app.backends.insert(SID.into(), backend);
        app.focus_terminal(SID.into());
        let mut pane = Self {
            app,
            ctx,
            session,
            jobs,
            modifiers: egui::Modifiers::NONE,
            _dir: dir,
        };
        let started = Instant::now();
        let expected = text.trim_matches(['(', ')']);
        while pane.app.backends[SID].word_at(ON_LINK.x, ON_LINK.y) != expected {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "text never arrived"
            );
            std::thread::sleep(Duration::from_millis(20));
            pane.frame(vec![]);
        }
        // Two frames: egui hit-tests against the widgets of the last frame.
        pane.frame(vec![egui::Event::PointerMoved(ON_LINK)]);
        pane.frame(vec![]);
        assert!(pane.app.loading.contains(&pane.key()), "hover resolves");
        pane
    }

    fn key(&self) -> String {
        let text = self.app.backends[SID].word_at(ON_LINK.x, ON_LINK.y);
        format!("target:{SID}:{}:{text}", self.session.cwd.display())
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::OutputCommand> {
        self.frame_at(None, events)
    }

    fn frame_at(
        &mut self,
        time: Option<f64>,
        events: Vec<egui::Event>,
    ) -> Vec<egui::OutputCommand> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time,
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            Viewer {
                app: &mut self.app,
                strip: false,
                project: Some("a".into()),
                tab: None,
                window: None,
                render_path: None,
                render_tab: None,
            }
            .terminal_view(ui, &self.session);
        });
        output.textures_delta.clear();
        output.platform_output.commands
    }

    fn resolve(&mut self, target: Option<services::Target>) {
        let key = self.key();
        self.app.loading.remove(&key);
        self.app.targets.insert(key, target);
        self.frame(vec![]);
    }

    fn modifier(&mut self, modifiers: egui::Modifiers) {
        self.modifiers = modifiers;
        self.frame(vec![egui::Event::ModifiersChanged(modifiers)]);
    }

    fn click(&mut self) -> Vec<egui::OutputCommand> {
        let mut commands = Vec::new();
        for pressed in [true, false] {
            commands.extend(self.frame(vec![egui::Event::PointerButton {
                pos: ON_LINK,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: self.modifiers,
            }]));
        }
        commands
    }

    #[cfg(target_os = "linux")]
    fn double_click(&mut self) -> Vec<egui::OutputCommand> {
        let mut commands = Vec::new();
        for (index, pressed) in [true, false, true, false].into_iter().enumerate() {
            commands.extend(self.frame_at(
                Some(1.0 + index as f64 * 0.01),
                vec![egui::Event::PointerButton {
                    pos: ON_LINK,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: self.modifiers,
                }],
            ));
        }
        commands
    }

    #[cfg(target_os = "linux")]
    fn middle_click(&mut self) {
        self.frame(vec![egui::Event::PointerButton {
            pos: ON_LINK,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: self.modifiers,
        }]);
    }

    fn menu_open(&self) -> bool {
        self.app.hover_popup.is_some()
    }

    fn opened_urls(&self) -> Vec<String> {
        self.jobs
            .try_iter()
            .filter_map(|job| match job {
                Job::Browser(url) => Some(url),
                _ => None,
            })
            .collect()
    }
}

/// Cmd on macOS, Ctrl elsewhere.
fn link_modifier() -> egui::Modifiers {
    if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND
    } else {
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND
    }
}

fn file() -> Option<services::Target> {
    Some(services::Target::File("/a/src/main.rs".into(), None, None))
}

#[test]
fn a_shell_opens_the_file_menu_on_a_plain_click_or_a_modifier() {
    let mut pane = Pane::new("src/main.rs", false);
    pane.resolve(file());
    assert!(!pane.menu_open(), "hover alone opens nothing");
    pane.click();
    assert!(pane.menu_open());

    let mut pane = Pane::new("src/main.rs", false);
    pane.resolve(file());
    pane.modifier(link_modifier());
    assert!(pane.menu_open());
}

#[test]
fn plain_click_opens_web_menu_in_mouse_mode() {
    let url = "https://example.com/group/project/-/merge_requests/357";
    for delayed in [false, true] {
        let mut pane = Pane::new(&format!("({url})"), true);
        if delayed {
            pane.click();
        }
        pane.resolve(Some(services::Target::Url(url.into())));
        if !delayed {
            pane.click();
        }
        assert!(pane.menu_open());
    }
}

#[test]
fn a_mouse_mode_app_opens_the_file_menu_on_a_click_but_not_a_bare_modifier() {
    let mut pane = Pane::new("src/main.rs", true);
    pane.resolve(file());
    pane.click();
    assert!(pane.menu_open(), "a plain click works as in a shell");

    let mut pane = Pane::new("src/main.rs", true);
    pane.resolve(file());
    pane.modifier(link_modifier());
    assert!(!pane.menu_open(), "a bare modifier can start Ctrl+C");
    assert!(pane.app.terminal_input_enabled(SID));
    pane.click();
    assert!(pane.menu_open());
}

#[test]
fn a_click_on_a_slow_target_opens_its_menu_when_it_resolves() {
    for mouse_mode in [false, true] {
        let mut pane = Pane::new("src/main.rs", mouse_mode);
        pane.click();
        assert!(!pane.menu_open());
        pane.resolve(file());
        assert!(pane.menu_open());
    }
}

#[test]
fn typing_or_leaving_the_window_drops_a_waiting_file_menu() {
    let key = egui::Event::Key {
        key: egui::Key::K,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for event in [
        key,
        egui::Event::Text("k".into()),
        egui::Event::Copy,
        egui::Event::Paste("k".into()),
        egui::Event::WindowFocused(false),
    ] {
        let mut pane = Pane::new("src/main.rs", false);
        pane.click();
        pane.frame(vec![event.clone()]);
        pane.resolve(file());
        assert!(!pane.menu_open(), "{event:?} must drop the request");
    }
}

#[test]
fn a_modified_click_in_a_mouse_mode_app_opens_links_that_are_no_file() {
    for (text, url) in [
        ("mailto:a@example.com", "mailto:a@example.com"),
        ("to=https://example.com/a", "https://example.com/a"),
    ] {
        let mut pane = Pane::new(text, true);
        pane.resolve(None);
        pane.click();
        assert!(pane.opened_urls().is_empty(), "a plain click opens nothing");
        pane.modifier(link_modifier());
        pane.click();
        assert_eq!(pane.opened_urls(), [url]);
        pane.frame(vec![]);
        assert!(pane.opened_urls().is_empty(), "the link opens once");
    }
}

#[test]
fn a_waiting_click_opens_an_unresolved_link_only_with_the_modifier() {
    for (modifiers, urls) in [
        (egui::Modifiers::NONE, vec![]),
        (link_modifier(), vec!["mailto:a@example.com"]),
    ] {
        let mut pane = Pane::new("mailto:a@example.com", true);
        pane.modifier(modifiers);
        pane.click();
        pane.modifier(egui::Modifiers::NONE);
        pane.resolve(None);
        assert_eq!(pane.opened_urls(), urls);
    }
}

#[cfg(target_os = "linux")]
fn middle_click_pastes(pane: &mut Pane) -> bool {
    pane.jobs.try_iter().for_each(drop);
    pane.middle_click();
    pane.jobs
        .try_iter()
        .any(|job| matches!(job, Job::PastePrimary(sid) if sid == SID))
}

#[cfg(target_os = "linux")]
#[test]
fn middle_click_requests_the_primary_selection_in_a_worker_job() {
    let mut pane = Pane::new("src/main.rs", false);
    assert!(
        middle_click_pastes(&mut pane),
        "a middle click asks the platform worker to paste PRIMARY"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn middle_click_paste_is_ignored_in_mouse_reporting_and_key_modes() {
    let mut mouse_app = Pane::new("src/main.rs", true);
    assert!(
        !middle_click_pastes(&mut mouse_app),
        "a mouse-reporting app owns the middle click"
    );

    let mut copy_mode = Pane::new("src/main.rs", false);
    copy_mode.app.key_modes.active = Some((
        SID.into(),
        super::super::key_modes::KeyMode::Copy { pending_g: false },
    ));
    assert!(
        !middle_click_pastes(&mut copy_mode),
        "a key mode blocks the paste"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn dragging_a_terminal_selection_sets_the_primary_selection() {
    let mut pane = Pane::new("hellohellohello", false);
    let start = egui::pos2(4.0, ON_LINK.y);
    let end = egui::pos2(80.0, ON_LINK.y);
    pane.frame(vec![
        egui::Event::PointerMoved(start),
        egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: pane.modifiers,
        },
    ]);
    pane.frame(vec![egui::Event::PointerMoved(end)]);
    let commands = pane.frame(vec![egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: pane.modifiers,
    }]);
    let settled: Vec<_> = commands
        .into_iter()
        .filter_map(|command| match command {
            egui::OutputCommand::TextSelectionSettled(text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(settled.len(), 1, "the selection is published once");
    assert!(
        settled[0].contains("hello"),
        "the selected text goes to PRIMARY, got {:?}",
        settled[0]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_plain_terminal_click_does_not_replace_the_primary_selection() {
    let mut pane = Pane::new("hellohellohello", false);
    let commands = pane.click();
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::TextSelectionSettled(_))),
        "an empty click leaves PRIMARY alone"
    );
    assert!(
        !pane
            .frame(vec![])
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::TextSelectionSettled(_)))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn double_clicking_a_terminal_word_sets_the_primary_selection() {
    let mut pane = Pane::new("hellohellohello", false);
    let commands = pane.double_click();
    let settled: Vec<_> = commands
        .into_iter()
        .filter_map(|command| match command {
            egui::OutputCommand::TextSelectionSettled(text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(settled, ["hellohellohello"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_mouse_drag_app_does_not_set_the_primary_selection() {
    let mut pane = Pane::new_tracking_drag("hellohellohello");
    let start = egui::pos2(4.0, ON_LINK.y);
    let end = egui::pos2(80.0, ON_LINK.y);
    let mut commands = pane.frame(vec![
        egui::Event::PointerMoved(start),
        egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: pane.modifiers,
        },
    ]);
    commands.extend(pane.frame(vec![egui::Event::PointerMoved(end)]));
    commands.extend(pane.frame(vec![egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: pane.modifiers,
    }]));
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::TextSelectionSettled(_))),
        "a mouse-reporting app owns the drag"
    );
}
