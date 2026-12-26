use super::whats_new::{CHANGELOG, NEWEST_ENTRIES, changelog_notes};
use super::*;
use crate::preferences::UiPreferences;

const LOG: &str = "# Changelog\n\n## Unreleased\n\n- newest\n\n## 1.2.0\n\n- one two\n\n## v1.1.0 (2026-01-01)\n\n- older\n";

#[test]
fn whats_new_shows_the_section_of_this_version() {
    let notes = changelog_notes(LOG, "1.2.0");
    assert_eq!((notes.text.as_str(), notes.exact), ("- one two", true));
    assert_eq!(changelog_notes(LOG, "1.1.0").text, "- older");
    assert_eq!(changelog_notes("no headings", "1.0.0").text, "");
}

#[test]
fn a_version_without_a_section_shows_only_the_newest_entries() {
    let entries: Vec<String> = (0..NEWEST_ENTRIES + 5)
        .map(|n| format!("- entry {n}\n  more of {n}"))
        .collect();
    let log = format!("## Unreleased\n\n{}\n", entries.join("\n"));
    let notes = changelog_notes(&log, "9.9.9");
    assert!(!notes.exact);
    let last = NEWEST_ENTRIES - 1;
    assert!(notes.text.starts_with("- entry 0\n"));
    assert!(notes.text.ends_with(&format!("  more of {last}")));
    // The bundled file never fills the page with the whole changelog.
    let bundled = changelog_notes(CHANGELOG, "9.9.9").text;
    let shown = bundled.lines().filter(|l| l.starts_with("- ")).count();
    assert!((1..=NEWEST_ENTRIES).contains(&shown), "{shown}");
}

#[test]
fn welcome_opens_only_on_the_first_run() {
    let mut prefs = UiPreferences::default();
    assert!(first_run(&prefs, 0));
    assert!(!first_run(&prefs, 2));
    prefs.welcome_seen = true;
    assert!(!first_run(&prefs, 0));
}

/// An app that ran `seen` before, after the start-up check.
fn started(seen: Option<&str>) -> (App, egui::Context, tempfile::TempDir) {
    let (mut app, ctx, dir) = crate::app::tests::support::fixture();
    app.preferences_writable = true;
    app.preferences.setup_completed = true;
    app.preferences.last_seen_version = seen.map(str::to_owned);
    app.onboarding_tick();
    (app, ctx, dir)
}

#[test]
fn an_update_shows_the_chip_until_it_is_opened_and_opens_no_page() {
    let (mut app, _ctx, _dir) = started(Some("0.0.1"));
    assert_eq!(app.center, CenterPage::Workspace);
    assert!(app.whats_new_pending());
    app.open_whats_new();
    assert_eq!(app.center, CenterPage::WhatsNew);
    assert!(!app.whats_new_pending(), "once per version");
    for seen in [None, Some(VERSION)] {
        let (app, _ctx, _dir) = started(seen);
        assert!(!app.whats_new_pending(), "{seen:?} is no update");
    }
}

#[cfg(feature = "test-support")]
#[test]
fn closing_the_chip_hides_it_and_opens_no_page() {
    use crate::app::tests::support::{agent_target, frame_press, painted_strings};
    let (mut app, ctx, _dir) = started(Some("0.0.1"));
    let paint = |app: &mut App, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 30.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                app.whats_new_chip(ui);
            });
        });
        output.textures_delta.clear();
        painted_strings(&output.shapes)
    };
    paint(&mut app, Vec::new());
    let text = format!("Updated to {VERSION} · What's new");
    assert!(paint(&mut app, Vec::new()).contains(&text));
    let close = agent_target(&ctx, "status-whats-new-close")
        .unwrap()
        .center();
    let chip = agent_target(&ctx, "status-whats-new").unwrap();
    assert!(chip.right() <= close.x, "the close button is at the end");
    paint(&mut app, vec![egui::Event::PointerMoved(close)]);
    paint(&mut app, vec![frame_press(close, true)]);
    paint(&mut app, vec![frame_press(close, false)]);
    assert!(!paint(&mut app, Vec::new()).contains(&text));
    assert_eq!(app.center, CenterPage::Workspace);
}

#[test]
fn welcome_page_launches_no_agent_and_sends_no_daemon_request() {
    let dir = tempfile::tempdir().expect("data dir");
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, Paths::at(dir.path().into()));
    app.preferences_writable = false;
    let (jobs, received) = std::sync::mpsc::channel();
    app.jobs = jobs.into();
    app.installed_agents = vec![crate::agent_launch::InstalledAgent {
        kind: "codex".into(),
        program: "codex".into(),
    }];
    app.open_welcome();
    assert_eq!(app.center, CenterPage::Welcome);
    for _ in 0..2 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.welcome_center(ui));
        output.textures_delta.clear();
    }
    // Only the hook status probe runs; no terminal, no agent, no install.
    let sent: Vec<Job> = received.try_iter().collect();
    assert!(sent.iter().all(|job| matches!(job, Job::HookStatus)));
    assert_eq!(app.post_create.by_tab.len(), 0);
}

#[test]
fn first_start_opens_welcome_once_and_remembers_the_version() {
    let dir = tempfile::tempdir().expect("data dir");
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, Paths::at(dir.path().into()));
    app.preferences_writable = true;
    app.apply_state(State::default());
    app.state_loaded = true;
    app.onboarding_tick();
    assert_eq!(app.center, CenterPage::Welcome);
    assert_eq!(app.preferences.last_seen_version.as_deref(), Some(VERSION));
    app.hide_center_overlay();
    app.onboarding_tick();
    assert_eq!(app.center, CenterPage::Workspace, "checked once per run");
}
