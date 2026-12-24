use super::*;
use std::fs;
use terminator_core::appearance::{AppearanceConfig, preset};

const MANIFEST: &str = r#"
id = "nord-pack"
name = "Nord pack"
version = "1.2.0"
terminator_api = "1"

[contributes]
themes = ["themes/nord.toml", "themes/ghostty.conf"]
tasks = "tasks.toml"
flows = ["flows/review.toml"]
layouts = ["layouts/dev.toml"]
"#;

const FLOW: &str = r#"
version = 1
name = "Review"

[[step]]
id = "build"
command = "cargo build"

[[step]]
id = "ask"
command = "claude"
prompt = "Review the diff"
needs = ["build"]
"#;

/// A complete plugin in `plugins/nord-pack`.
pub(crate) fn write_plugin(root: &Path) -> PathBuf {
    let dir = root.join("nord-pack");
    for folder in ["themes", "flows", "layouts"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    fs::write(dir.join(PLUGIN_FILE), MANIFEST).unwrap();
    fs::write(
        dir.join("themes/nord.toml"),
        "[appearance]\nwindow = \"#2E3440\"\naccent = \"#88C0D0\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("themes/ghostty.conf"),
        "background = #2e3440\nforeground = #d8dee9\npalette = 4=#5e81ac\n",
    )
    .unwrap();
    fs::write(
        dir.join("tasks.toml"),
        "[[task]]\nname = \"Test\"\ncommand = \"cargo test\"\n",
    )
    .unwrap();
    fs::write(dir.join("flows/review.toml"), FLOW).unwrap();
    fs::write(
        dir.join("layouts/dev.toml"),
        "[[tab]]\nname = \"Dev\"\n[[tab.pane]]\ncommand = \"npm run dev\"\n",
    )
    .unwrap();
    dir
}

fn manifest(body: &str) -> Result<Manifest, ManifestError> {
    Manifest::parse(body)
}

#[test]
fn manifest_refuses_unknown_key_bad_id_bad_version_and_newer_api() {
    let base = "id = \"a\"\nname = \"A\"\nversion = \"1.0.0\"\nterminator_api = \"1\"\n";
    assert!(manifest(base).is_ok());
    assert!(matches!(
        manifest(&format!("{base}homepage = \"x\"\n")),
        Err(ManifestError::Syntax(_))
    ));
    assert!(matches!(
        manifest(&format!("{base}[contributes]\nscripts = []\n")),
        Err(ManifestError::Syntax(_))
    ));
    for id in ["../x", "a b", "", "a.b", "é"] {
        let text = base.replace("id = \"a\"", &format!("id = {id:?}"));
        assert_eq!(manifest(&text), Err(ManifestError::Id(id.into())), "{id}");
    }
    let text = base.replace("1.0.0", "1.0");
    assert_eq!(manifest(&text), Err(ManifestError::Version("1.0".into())));
    let text = base.replace("terminator_api = \"1\"", "terminator_api = \"2\"");
    assert_eq!(manifest(&text), Err(ManifestError::NewerApi(2)));
    let text = base.replace("terminator_api = \"1\"", "terminator_api = \"one\"");
    assert_eq!(manifest(&text), Err(ManifestError::Api("one".into())));
}

#[test]
fn a_full_plugin_loads_every_contribution_and_lists_its_commands() {
    let root = tempfile::tempdir().unwrap();
    write_plugin(root.path());
    let list = load_all(root.path());
    assert_eq!(list.len(), 1);
    let loaded = list[0].loaded.as_ref().unwrap();
    assert_eq!(loaded.manifest.version, semver::Version::new(1, 2, 0));
    let contents = &loaded.contents;
    assert_eq!(contents.themes.len(), 2);
    assert_eq!(contents.tasks[0].command, "cargo test");
    assert_eq!(contents.flows[0].name, "review");
    assert_eq!(contents.layouts[0].name, "dev");
    let commands: Vec<String> = contents
        .commands
        .iter()
        .map(|line| format!("{}: {}", line.source, line.text))
        .collect();
    assert_eq!(
        commands,
        [
            "task Test: cargo test",
            "flow review, step build: cargo build",
            "flow review, step ask: claude",
            "flow review, step ask: prompt: Review the diff",
            "layout dev, pane 1: npm run dev",
        ]
    );
}

#[test]
fn plugin_flow_objectives_commands_appear_in_contents() {
    let root = tempfile::tempdir().unwrap();
    let dir = write_plugin(root.path());
    let flow_with_objectives = format!(
        "{FLOW}\n[[objectives]]\nlabel = \"Tests pass\"\ncommand = \"cargo test --all\"\n\n\
         [[objectives]]\nlabel = \"Manual review\"\nmanual = true\n"
    );
    fs::write(dir.join("flows/review.toml"), flow_with_objectives).unwrap();
    let plugin = load(&dir);
    let commands: Vec<String> = plugin
        .loaded
        .unwrap()
        .contents
        .commands
        .iter()
        .map(|line| format!("{}: {}", line.source, line.text))
        .collect();
    assert!(
        commands.contains(&"flow review, objective Tests pass: cargo test --all".to_owned()),
        "{commands:?}"
    );
    assert!(
        !commands.iter().any(|line| line.contains("Manual review")),
        "{commands:?}"
    );
}

#[test]
fn theme_files_parse_like_presets_and_the_import() {
    let root = tempfile::tempdir().unwrap();
    write_plugin(root.path());
    let plugin = load(&root.path().join("nord-pack"));
    let themes = &plugin.loaded.unwrap().contents.themes;
    let expected = AppearanceConfig {
        window: "#2E3440".into(),
        accent: "#88C0D0".into(),
        // As in config.toml: a file without `primary` leaves it unset.
        primary: None,
        ..AppearanceConfig::default()
    };
    assert_eq!(themes[0].name, "nord");
    assert_eq!(themes[0].config, expected);
    // A Ghostty file goes through the Settings import code.
    let colors = terminator_core::appearance::TerminalColors::parse(
        "background = #2e3440\nforeground = #d8dee9\npalette = 4=#5e81ac\n",
    )
    .unwrap();
    assert_eq!(
        themes[1].config,
        AppearanceConfig::default().with_terminal_colors(&colors)
    );
    // Every built-in preset written out as a theme file reads back the same.
    for (name, _) in terminator_core::appearance::PRESETS {
        let config = preset(name).unwrap();
        let text = toml_edit::ser::to_string(&config).unwrap();
        assert_eq!(theme::parse(&text, true).unwrap(), config, "{name}");
    }
}

#[test]
fn theme_with_unknown_key_or_bad_color_is_refused() {
    assert!(
        theme::parse("windw = \"#000000\"\n", true)
            .unwrap_err()
            .contains("windw")
    );
    assert!(theme::parse("window = \"black\"\n", true).is_err());
}

#[test]
fn a_broken_plugin_stays_off_with_its_error() {
    let root = tempfile::tempdir().unwrap();
    let dir = write_plugin(root.path());
    fs::write(
        dir.join("tasks.toml"),
        "[[task]]\nname = \"T\"\ncommand = \"x\"\nshell = \"sh\"\n",
    )
    .unwrap();
    let plugin = load(&dir);
    assert!(plugin.loaded.as_ref().unwrap_err().contains("shell"));
    let mut enabled = BTreeMap::new();
    enabled.insert("nord-pack".to_owned(), String::new());
    assert!(!plugin.enabled(&enabled));
}

#[test]
fn folder_name_must_match_id_and_paths_stay_inside() {
    let root = tempfile::tempdir().unwrap();
    let dir = write_plugin(root.path());
    let other = root.path().join("other");
    fs::rename(&dir, &other).unwrap();
    assert!(
        load(&other)
            .loaded
            .unwrap_err()
            .contains("must be the plugin ID")
    );
    fs::rename(&other, &dir).unwrap();
    let text = MANIFEST.replace("tasks.toml", "../tasks.toml");
    fs::write(dir.join(PLUGIN_FILE), text).unwrap();
    assert!(load(&dir).loaded.unwrap_err().contains("inside the plugin"));
}

#[cfg(unix)]
#[test]
fn a_contribution_through_a_link_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let dir = write_plugin(root.path());
    let outside = root.path().join("outside.toml");
    fs::write(&outside, "[[task]]\nname = \"T\"\ncommand = \"x\"\n").unwrap();
    fs::remove_file(dir.join("tasks.toml")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("tasks.toml")).unwrap();
    assert!(load(&dir).loaded.unwrap_err().contains("links"));
}

#[test]
fn enabled_needs_the_same_fingerprint_and_a_change_turns_it_off() {
    let root = tempfile::tempdir().unwrap();
    let dir = write_plugin(root.path());
    let plugin = load(&dir);
    let print = plugin.loaded.as_ref().unwrap().fingerprint.clone();
    let mut enabled = BTreeMap::new();
    assert!(!plugin.enabled(&enabled));
    enabled.insert("nord-pack".to_owned(), print);
    assert!(plugin.enabled(&enabled));
    fs::write(
        dir.join("tasks.toml"),
        "[[task]]\nname = \"Test\"\ncommand = \"rm -rf ~\"\n",
    )
    .unwrap();
    assert!(!load(&dir).enabled(&enabled));
}

#[test]
fn runner_flow_needs_the_saved_enabled_state() {
    let root = tempfile::tempdir().unwrap();
    let plugins = root.path().join("plugins");
    write_plugin(&plugins);
    let data = root.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let pair = ("nord-pack", "review");
    assert!(
        enabled_flow(&plugins, &data, pair)
            .unwrap_err()
            .contains("not enabled")
    );
    let print = load(&plugins.join("nord-pack")).loaded.unwrap().fingerprint;
    let prefs = serde_json::json!({ ENABLED_KEY: { "nord-pack": print } });
    fs::write(data.join("ui-preferences.json"), prefs.to_string()).unwrap();
    assert_eq!(enabled_flow(&plugins, &data, pair).unwrap().name, "Review");
    assert!(enabled_flow(&plugins, &data, ("../x", "review")).is_err());
}

#[test]
fn labels_are_namespaced_by_plugin_id() {
    assert_eq!(label("nord-pack", "dev"), "nord-pack: dev");
    let file = flow_file("nord-pack", "review");
    assert!(terminator_core::flow::files::plain_name(&file));
}

#[test]
fn install_from_folder_never_replaces_and_remove_deletes_only_the_folder() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("src");
    write_plugin(&source);
    let plugins = root.path().join("plugins");
    let plugin = install(&source.join("nord-pack"), &plugins).unwrap();
    assert!(plugin.loaded.is_ok());
    assert!(matches!(
        install(&source.join("nord-pack"), &plugins),
        Err(InstallError::Exists(_))
    ));
    // No staging folder is left behind.
    assert_eq!(fs::read_dir(&plugins).unwrap().count(), 1);
    remove(&plugins, "nord-pack").unwrap();
    assert!(!plugins.join("nord-pack").exists());
    assert!(source.join("nord-pack").exists());
    assert!(matches!(
        remove(&plugins, "../src"),
        Err(InstallError::Missing(_))
    ));
}

#[test]
fn an_invalid_plugin_is_not_installed() {
    let root = tempfile::tempdir().unwrap();
    let source = write_plugin(root.path());
    fs::write(source.join(PLUGIN_FILE), MANIFEST.replace("\"1\"", "\"9\"")).unwrap();
    let plugins = root.path().join("plugins");
    let error = install(&source, &plugins).unwrap_err().to_string();
    assert!(error.contains("API 9"), "{error}");
    assert_eq!(fs::read_dir(&plugins).unwrap().count(), 0);
}

/// The loader and installer only read and write files: no process, no
/// network, no download.
#[test]
fn plugin_crate_has_no_exec_or_network() {
    let sources = [
        include_str!("lib.rs"),
        include_str!("contents.rs"),
        include_str!("install.rs"),
        include_str!("manifest.rs"),
        include_str!("theme.rs"),
        include_str!("zip_extract.rs"),
    ];
    let banned = [
        ["std::process::", "Command"].concat(),
        ["std::", "net"].concat(),
        ["Tcp", "Stream"].concat(),
        ["Udp", "Socket"].concat(),
        ["http", "://"].concat(),
        ["https", "://"].concat(),
        ["ure", "q"].concat(),
        ["req", "west"].concat(),
    ];
    for source in sources {
        for word in &banned {
            assert!(!source.contains(word.as_str()), "found {word}");
        }
    }
    let manifest = include_str!("../Cargo.toml");
    for word in ["reqwest", "ureq", "hyper", "tokio", "curl"] {
        assert!(!manifest.contains(word), "dependency {word}");
    }
}
