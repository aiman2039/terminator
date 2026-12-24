//! A plugin's contributions, read and checked with the formats of the
//! user's own files. Every file must be a plain file inside the plugin
//! folder (no link, no `..`), and every unknown key is an error.
use crate::manifest::Contributes;
use serde::Deserialize;
use std::path::{Component, Path};
use terminator_core::appearance::AppearanceConfig;
use terminator_core::flow::{self, Draft, Flow};

/// Largest contribution file.
pub(crate) const MAX_FILE: u64 = 1024 * 1024;
/// Most panes in one layout, as for `.terminator/layout.toml`.
const MAX_PANES: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub config: AppearanceConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub name: String,
    pub command: String,
    /// Working folder relative to the project folder.
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "yes")]
    pub enter: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginFlow {
    /// The file name without `.toml`.
    pub name: String,
    pub flow: Flow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The file name without `.toml`.
    pub name: String,
    /// The file text, in the `.terminator/layout.toml` format.
    pub text: String,
}

/// One command a plugin can type or send, shown before it is enabled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    /// Where it is, for example `task Test` or `flow review, step build`.
    pub source: String,
    pub text: String,
}

/// Everything a plugin adds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub themes: Vec<Theme>,
    pub tasks: Vec<Task>,
    pub flows: Vec<PluginFlow>,
    pub layouts: Vec<Layout>,
    /// Every command of the tasks, flows and layouts.
    pub commands: Vec<CommandLine>,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskFile {
    #[serde(default)]
    task: Vec<Task>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutFile {
    #[serde(default)]
    tab: Vec<LayoutTab>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutTab {
    #[serde(default)]
    #[expect(dead_code, reason = "a checked key; the GUI reads the tab name")]
    name: Option<String>,
    #[serde(default)]
    pane: Vec<LayoutPane>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutPane {
    #[serde(default)]
    #[expect(dead_code, reason = "a checked key; the GUI reads it")]
    split: Option<Split>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    #[expect(dead_code, reason = "a checked key; the GUI reads it")]
    enter: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Split {
    Right,
    Down,
}

/// Only plain parts: no root, no `..`.
pub(crate) fn relative(path: &Path) -> bool {
    path.components().next().is_some()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

/// Read `rel` inside `dir`: a plain file, never through a link.
pub(crate) fn read_inside(dir: &Path, rel: &str) -> Result<String, String> {
    let path = Path::new(rel);
    if !relative(path) {
        return Err(format!("{rel}: must be a path inside the plugin folder"));
    }
    let mut at = dir.to_path_buf();
    for part in path.components() {
        at.push(part);
        let meta = std::fs::symlink_metadata(&at).map_err(|e| format!("{rel}: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("{rel}: links are not allowed"));
        }
    }
    let meta = std::fs::symlink_metadata(&at).map_err(|e| format!("{rel}: {e}"))?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(format!("{rel}: must be a file of at most 1 MiB"));
    }
    std::fs::read_to_string(&at).map_err(|e| format!("{rel}: {e}"))
}

/// The contribution's name: its file name without the extension.
fn stem(rel: &str) -> Result<String, String> {
    let name = Path::new(rel)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if flow::files::plain_name(&name) {
        Ok(name)
    } else {
        Err(format!(
            "{rel}: the file name must be letters, digits, '-' or '_'"
        ))
    }
}

fn one_line(text: &str) -> bool {
    !text.contains(['\n', '\r'])
}

fn cwd_ok(cwd: Option<&str>) -> bool {
    cwd.map(str::trim)
        .filter(|cwd| !cwd.is_empty())
        .is_none_or(|cwd| flow::inside_project(Path::new(cwd)))
}

/// Read and check every contribution. `read` gives a file's text.
pub(crate) fn load(
    spec: &Contributes,
    read: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<Contents, String> {
    let mut contents = Contents::default();
    for rel in &spec.themes {
        let name = stem(rel)?;
        let toml = Path::new(rel).extension().is_some_and(|ext| ext == "toml");
        let config = crate::theme::parse(&read(rel)?, toml).map_err(|e| format!("{rel}: {e}"))?;
        contents.themes.push(Theme { name, config });
    }
    if let Some(rel) = &spec.tasks {
        load_tasks(&mut contents, rel, &read(rel)?)?;
    }
    for rel in &spec.flows {
        load_flow(&mut contents, rel, &read(rel)?)?;
    }
    for rel in &spec.layouts {
        load_layout(&mut contents, rel, read(rel)?)?;
    }
    unique(contents.themes.iter().map(|t| &t.name), "theme")?;
    unique(contents.tasks.iter().map(|t| &t.name), "task")?;
    unique(contents.flows.iter().map(|f| &f.name), "flow")?;
    unique(contents.layouts.iter().map(|l| &l.name), "layout")?;
    Ok(contents)
}

fn unique<'a>(names: impl Iterator<Item = &'a String>, kind: &str) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(format!("Two {kind}s have the name {name:?}"));
        }
    }
    Ok(())
}

fn load_tasks(contents: &mut Contents, rel: &str, text: &str) -> Result<(), String> {
    let file: TaskFile = toml_edit::de::from_str(text).map_err(|e| format!("{rel}: {e}"))?;
    for mut task in file.task {
        task.name = String::from(task.name.trim());
        task.command = String::from(task.command.trim());
        task.cwd = task
            .cwd
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty());
        if task.name.is_empty() || task.command.is_empty() || !one_line(&task.name) {
            return Err(format!(
                "{rel}: every task needs a one-line name and a command"
            ));
        }
        if !cwd_ok(task.cwd.as_deref()) {
            return Err(format!(
                "{rel}: task {:?}: cwd must stay inside the project",
                task.name
            ));
        }
        contents.commands.push(CommandLine {
            source: format!("task {}", task.name),
            text: task.command.clone(),
        });
        contents.tasks.push(task);
    }
    Ok(())
}

fn load_flow(contents: &mut Contents, rel: &str, text: &str) -> Result<(), String> {
    let name = stem(rel)?;
    let flow = flow::parse(text).map_err(|e| format!("{rel}: {e}"))?;
    let draft: Draft = toml_edit::de::from_str(text).map_err(|e| format!("{rel}: {e}"))?;
    for step in &draft.steps {
        let source = format!("flow {name}, step {}", step.id);
        let texts = step.command.iter().map(|c| ("", c.as_str()));
        let prompts = step.prompt.iter().map(|p| ("prompt: ", p.as_str()));
        let agents = step.agents.iter().map(|a| ("agent: ", a.as_str()));
        for (label, text) in texts.chain(prompts).chain(agents) {
            contents.commands.push(CommandLine {
                source: source.clone(),
                text: format!("{label}{text}"),
            });
        }
    }
    for obj in &draft.objectives {
        if let Some(command) = &obj.command {
            contents.commands.push(CommandLine {
                source: format!("flow {name}, objective {}", obj.label),
                text: command.clone(),
            });
        }
    }
    if let Some(rules) = &draft.rules {
        contents.commands.push(CommandLine {
            source: format!("flow {name}, rules"),
            text: rules.clone(),
        });
    }
    contents.flows.push(PluginFlow { name, flow });
    Ok(())
}

fn load_layout(contents: &mut Contents, rel: &str, text: String) -> Result<(), String> {
    let name = stem(rel)?;
    let file: LayoutFile = toml_edit::de::from_str(&text).map_err(|e| format!("{rel}: {e}"))?;
    let panes: Vec<&LayoutPane> = file.tab.iter().flat_map(|tab| &tab.pane).collect();
    if panes.is_empty() || panes.len() > MAX_PANES {
        return Err(format!("{rel}: a layout needs 1 to {MAX_PANES} panes"));
    }
    for (index, pane) in panes.iter().enumerate() {
        if !cwd_ok(pane.cwd.as_deref()) {
            return Err(format!("{rel}: a pane folder must stay inside the project"));
        }
        let Some(command) = pane
            .command
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        if !one_line(command) {
            return Err(format!("{rel}: a pane command must be one line"));
        }
        contents.commands.push(CommandLine {
            source: format!("layout {name}, pane {}", index.saturating_add(1)),
            text: command.to_owned(),
        });
    }
    contents.layouts.push(Layout { name, text });
    Ok(())
}
