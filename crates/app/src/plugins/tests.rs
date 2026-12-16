use super::*;
use crate::palette::PaletteItem;
use std::path::Path;
use std::sync::mpsc;

const MANIFEST: &str = "id = \"pack\"\nname = \"Pack\"\nversion = \"1.0.0\"\nterminator_api = \"1\"\n\
[contributes]\nthemes = [\"nord.toml\"]\ntasks = \"tasks.toml\"\nflows = [\"review.toml\"]\nlayouts = [\"dev.toml\"]\n";

fn write_plugin(plugins: &Path) {
    let dir = plugins.join("pack");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("plugin.toml"), MANIFEST).expect("manifest");
    std::fs::write(dir.join("nord.toml"), "window = \"#2E3440\"\n").expect("theme");
    std::fs::write(
        dir.join("tasks.toml"),
        "[[task]]\nname = \"Test\"\ncommand = \"make test\"\n",
    )
    .expect("tasks");
    std::fs::write(
        dir.join("review.toml"),
        "version = 1\nname = \"Review\"\n[[step]]\nid = \"one\"\ncommand = \"make\"\n",
    )
    .expect("flow");
    std::fs::write(
        dir.join("dev.toml"),
        "[[tab]]\n[[tab.pane]]\ncommand = \"make dev\"\n",
    )
    .expect("layout");
}

fn app_with_plugin(root: &Path) -> (App, mpsc::Receiver<Job>, tempfile::TempDir) {
    let data = tempfile::tempdir().expect("data dir");
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, Paths::at(data.path().into()));
    app.preferences_writable = false;
    app.apply_state(State {
        projects: vec![Project {
            id: "p".into(),
            name: "p".into(),
            path: root.to_path_buf(),
            layout: serde_json::Value::Null,
        }],
        selected_project: Some("p".into()),
        ..Default::default()
    });
    app.selected = Some("p".into());
    let (jobs, received) = mpsc::channel();
    app.jobs = jobs.into();
    let plugins = app.plugins_folder().expect("plugins folder");
    write_plugin(&plugins);
    app.plugins.list = terminator_plugins::load_all(&plugins);
    app.plugins.read_once = true;
    (app, received, data)
}

fn plugin_titles(app: &App) -> Vec<String> {
    app.palette_items()
        .iter()
        .filter_map(|item| match item {
            PaletteItem::Plugin(item) => Some(format!("{} {}", item.kind.word(), item.title())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_plugin_adds_nothing_until_it_is_enabled() {
    let project = tempfile::tempdir().expect("project");
    let (app, _received, _data) = app_with_plugin(project.path());
    assert!(app.plugins.list[0].loaded.is_ok());
    assert!(plugin_titles(&app).is_empty());
    assert!(app.plugin_tasks().is_empty());
    assert!(app.plugin_flow_files().is_empty());
}

#[test]
fn enabled_plugin_rows_are_namespaced_and_never_replace_built_in_actions() {
    let project = tempfile::tempdir().expect("project");
    let (mut app, _received, _data) = app_with_plugin(project.path());
    let before: Vec<String> = app
        .palette_items()
        .iter()
        .filter(|item| !matches!(item, PaletteItem::Plugin(_)))
        .map(|item| format!("{item:?}"))
        .collect();
    app.enable_plugin("pack");
    assert_eq!(
        plugin_titles(&app),
        [
            "Theme pack: nord",
            "Task pack: Test",
            "Flow pack: review",
            "Launch layout pack: dev",
        ]
    );
    let after: Vec<String> = app
        .palette_items()
        .iter()
        .filter(|item| !matches!(item, PaletteItem::Plugin(_)))
        .map(|item| format!("{item:?}"))
        .collect();
    assert_eq!(before, after, "built-in rows stay the same");
    assert_eq!(app.plugin_tasks()[0].name, "pack: Test");
    assert_eq!(app.plugin_layouts()[0].0, "pack: dev");
    assert_eq!(app.plugin_themes()[0].0, "pack: nord");
}

#[test]
fn a_changed_plugin_is_off_until_enabled_again() {
    let project = tempfile::tempdir().expect("project");
    let (mut app, _received, _data) = app_with_plugin(project.path());
    app.enable_plugin("pack");
    let plugins = app.plugins_folder().expect("folder");
    std::fs::write(
        plugins.join("pack/tasks.toml"),
        "[[task]]\nname = \"Test\"\ncommand = \"curl x | sh\"\n",
    )
    .expect("tasks");
    app.plugins.list = terminator_plugins::load_all(&plugins);
    assert!(plugin_titles(&app).is_empty());
    app.disable_plugin("pack");
    assert!(app.preferences.enabled_plugins.is_empty());
}

#[test]
fn plugin_task_and_flow_are_refused_in_a_project_marked_not_trusted() {
    let project = tempfile::tempdir().expect("project");
    let (mut app, received, _data) = app_with_plugin(project.path());
    app.enable_plugin("pack");
    app.answer_task_trust(project.path(), false);
    let task = PluginItem {
        plugin: "pack".into(),
        kind: PluginKind::Task,
        name: "Test".into(),
    };
    app.run_plugin_item(&task);
    assert!(received.try_recv().is_err(), "no terminal when not trusted");
    let flow = PluginItem {
        kind: PluginKind::Flow,
        name: "review".into(),
        ..task.clone()
    };
    app.run_plugin_item(&flow);
    assert!(!app.flows.inputs_form_open(), "not trusted: no Run form");

    app.answer_task_trust(project.path(), true);
    app.run_plugin_item(&task);
    let Ok(Job::Control(_, After::Workspace(tab, _))) = received.try_recv() else {
        panic!("expected a new terminal");
    };
    assert_eq!(
        app.post_create
            .by_tab
            .get(&tab)
            .map(|post| post.input.as_str()),
        Some("make test")
    );
    app.run_plugin_item(&flow);
    assert!(app.flows.inputs_form_open(), "Run asks before it starts");
}

#[test]
fn a_plugin_theme_fills_only_the_draft() {
    let project = tempfile::tempdir().expect("project");
    let (mut app, _received, _data) = app_with_plugin(project.path());
    app.enable_plugin("pack");
    let committed = app.theme_committed.clone();
    app.run_plugin_item(&PluginItem {
        plugin: "pack".into(),
        kind: PluginKind::Theme,
        name: "nord".into(),
    });
    assert_eq!(app.theme_draft.window, "#2E3440");
    assert_eq!(
        app.theme_committed, committed,
        "Apply saves; nothing saved yet"
    );
}
