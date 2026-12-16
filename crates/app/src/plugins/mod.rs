//! Data-only plugins in the GUI (`terminator_plugins`): the installed list,
//! install and remove jobs, the enabled state, and the contributions of
//! enabled plugins as `plugin-id: name` rows in Settings → Appearance, Run
//! task…, Run flow…, Open launch layout and Find Action.
//!
//! Files are read and written on worker threads. Install takes a picked
//! local folder or `.zip` only. A plugin is on only after Enable, which
//! shows every command first, and only with that exact content. Plugin
//! tasks, flows and layouts run only on an explicit Run or Open, with the
//! trust rules of the user's own files: a project marked not trusted
//! refuses them.
#[cfg(test)]
mod tests;

use crate::*;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use terminator_plugins::{Loaded, Plugin, label};

/// The installed plugins and the Settings → Plugins jobs.
#[derive(Default)]
pub(crate) struct PluginsState {
    pub(crate) list: Vec<Plugin>,
    read_once: bool,
    loading: Option<Receiver<Vec<Plugin>>>,
    job: Option<Receiver<Result<String, String>>>,
    /// The last install or remove result: success and text.
    pub(crate) note: Option<(bool, String)>,
    /// The plugin whose commands show before Enable.
    pub(crate) confirm_enable: Option<String>,
    /// The plugin whose Remove waits for confirmation.
    pub(crate) confirm_remove: Option<String>,
}

impl PluginsState {
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }
}

/// What a plugin contribution is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginKind {
    Theme,
    Task,
    Flow,
    Layout,
}

impl PluginKind {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Task => "Task",
            Self::Flow => "Flow",
            Self::Layout => "Launch layout",
        }
    }
}

/// One contribution of an enabled plugin (a Find Action row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginItem {
    pub(crate) plugin: String,
    pub(crate) kind: PluginKind,
    pub(crate) name: String,
}

impl PluginItem {
    /// `plugin-id: name`.
    pub(crate) fn title(&self) -> String {
        label(&self.plugin, &self.name)
    }
}

impl App {
    /// `plugins` next to `config.toml`.
    pub(crate) fn plugins_folder(&self) -> Option<PathBuf> {
        let config = terminator_core::appearance::config_path(&self.paths).ok()?;
        terminator_plugins::plugins_dir(&config)
    }

    /// The enabled plugins, by ID.
    pub(crate) fn enabled_plugins(&self) -> impl Iterator<Item = (&str, &Loaded)> {
        self.plugins.list.iter().filter_map(|plugin| {
            let loaded = plugin.loaded.as_ref().ok()?;
            plugin
                .enabled(&self.preferences.enabled_plugins)
                .then_some((plugin.folder.as_str(), loaded))
        })
    }

    /// Per frame: the first read, and finished reads and jobs.
    pub(crate) fn plugins_frame(&mut self, ctx: &egui::Context) {
        if !self.plugins.read_once {
            self.plugins.read_once = true;
            self.reload_plugins();
        }
        if let Some(receiver) = &self.plugins.loading
            && let Ok(list) = receiver.try_recv()
        {
            self.plugins.loading = None;
            self.plugins.list = list;
        }
        if let Some(receiver) = &self.plugins.job
            && let Ok(result) = receiver.try_recv()
        {
            self.plugins.job = None;
            self.plugins.note = Some(match result {
                Ok(text) => (true, text),
                Err(text) => (false, text),
            });
            self.reload_plugins();
        }
        if self.plugins.loading.is_some() || self.plugins.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Read the plugins folder again on a worker thread.
    pub(crate) fn reload_plugins(&mut self) {
        let Some(dir) = self.plugins_folder() else {
            return;
        };
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new()
            .name("plugins-read".into())
            .spawn(move || {
                let _ = sender.send(terminator_plugins::load_all(&dir));
            });
        if spawned.is_ok() {
            self.plugins.loading = Some(receiver);
        }
    }

    fn plugin_job(&mut self, job: impl FnOnce(PathBuf) -> Result<String, String> + Send + 'static) {
        let Some(dir) = self.plugins_folder() else {
            self.plugins.note = Some((false, "No configuration folder.".into()));
            return;
        };
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new()
            .name("plugins-job".into())
            .spawn(move || {
                let _ = sender.send(job(dir));
            });
        match spawned {
            Ok(_) => self.plugins.job = Some(receiver),
            Err(error) => self.plugins.note = Some((false, error.to_string())),
        }
    }

    /// Install the picked local folder or `.zip`. It stays off.
    pub(crate) fn install_plugin(&mut self, source: PathBuf) {
        self.plugin_job(move |dir| {
            let plugin = terminator_plugins::install(&source, &dir).map_err(|e| e.to_string())?;
            Ok(format!(
                "Installed {}. It stays off until you enable it.",
                plugin.folder
            ))
        });
    }

    /// Remove an installed plugin and forget its enabled state.
    pub(crate) fn remove_plugin(&mut self, id: &str) {
        self.preferences.enabled_plugins.remove(id);
        self.plugins.confirm_remove = None;
        let id = id.to_owned();
        self.plugin_job(move |dir| {
            terminator_plugins::remove(&dir, &id).map_err(|e| e.to_string())?;
            Ok(format!("Removed {id}."))
        });
    }

    /// Enable a checked plugin with the content the user saw.
    pub(crate) fn enable_plugin(&mut self, id: &str) {
        self.plugins.confirm_enable = None;
        if let Some(loaded) = self
            .plugins
            .list
            .iter()
            .find(|plugin| plugin.folder == id)
            .and_then(|plugin| plugin.loaded.as_ref().ok())
        {
            self.preferences
                .enabled_plugins
                .insert(id.to_owned(), loaded.fingerprint.clone());
        }
    }

    pub(crate) fn disable_plugin(&mut self, id: &str) {
        self.preferences.enabled_plugins.remove(id);
    }

    /// Every contribution of the enabled plugins, for Find Action.
    pub(crate) fn plugin_items(&self) -> Vec<PluginItem> {
        let mut items = Vec::new();
        for (id, loaded) in self.enabled_plugins() {
            let contents = &loaded.contents;
            let names = (contents.themes.iter().map(|t| (PluginKind::Theme, &t.name)))
                .chain(contents.tasks.iter().map(|t| (PluginKind::Task, &t.name)))
                .chain(contents.flows.iter().map(|f| (PluginKind::Flow, &f.name)))
                .chain(
                    contents
                        .layouts
                        .iter()
                        .map(|l| (PluginKind::Layout, &l.name)),
                );
            items.extend(names.map(|(kind, name)| PluginItem {
                plugin: id.to_owned(),
                kind,
                name: name.clone(),
            }));
        }
        items
    }

    /// The enabled plugins' tasks, for Run task….
    pub(crate) fn plugin_tasks(&self) -> Vec<crate::tasks::TaskDef> {
        self.enabled_plugins()
            .flat_map(|(id, loaded)| {
                loaded
                    .contents
                    .tasks
                    .iter()
                    .map(move |task| crate::tasks::TaskDef {
                        name: label(id, &task.name),
                        command: task.command.clone(),
                        cwd: task.cwd.clone(),
                        enter: task.enter,
                        source: crate::tasks::TaskSource::Plugin,
                    })
            })
            .collect()
    }

    /// The enabled plugins' flows, for Run flow….
    pub(crate) fn plugin_flow_files(&self) -> Vec<crate::flows::FlowFile> {
        self.enabled_plugins()
            .flat_map(|(id, loaded)| {
                loaded
                    .contents
                    .flows
                    .iter()
                    .map(move |file| crate::flows::FlowFile {
                        file: terminator_plugins::flow_file(id, &file.name),
                        flow: Ok((label(id, &file.flow.name), file.flow.steps.len())),
                        inputs: file.flow.inputs.clone().into_iter().collect(),
                        plugin: Some((id.to_owned(), file.name.clone())),
                    })
            })
            .collect()
    }

    /// The enabled plugins' launch layouts: label and file text.
    pub(crate) fn plugin_layouts(&self) -> Vec<(String, String)> {
        self.enabled_plugins()
            .flat_map(|(id, loaded)| {
                (loaded.contents.layouts.iter()).map(move |l| (label(id, &l.name), l.text.clone()))
            })
            .collect()
    }

    /// The enabled plugins' themes: label and configuration.
    pub(crate) fn plugin_themes(&self) -> Vec<(String, AppearanceConfig)> {
        self.enabled_plugins()
            .flat_map(|(id, loaded)| {
                (loaded.contents.themes.iter()).map(move |t| (label(id, &t.name), t.config.clone()))
            })
            .collect()
    }

    /// A theme fills the Settings draft only; Apply saves it.
    pub(crate) fn preview_plugin_theme(&mut self, config: &AppearanceConfig) {
        self.theme_draft.copy_colors(config);
        // Plugin colors would not show while the OS picks a preset.
        self.theme_draft.follow.follow_os_theme = false;
    }

    /// A Find Action row: the same explicit paths as the windows.
    pub(crate) fn run_plugin_item(&mut self, item: &PluginItem) {
        let title = item.title();
        match item.kind {
            PluginKind::Theme => {
                let Some((_, config)) = self.plugin_themes().into_iter().find(|(l, _)| *l == title)
                else {
                    return;
                };
                self.open_settings();
                self.request_settings_section(crate::settings_ui::SettingsSection::Appearance);
                self.preview_plugin_theme(&config);
                self.info = Some(format!("{title} fills the theme draft. Apply saves it."));
            }
            PluginKind::Task => {
                let Some(task) = self.plugin_tasks().into_iter().find(|t| t.name == title) else {
                    return;
                };
                let Some(project) = self.selected_project() else {
                    self.info = Some("Select a local project, then run a task.".into());
                    return;
                };
                let (id, root) = (project.id.clone(), project.path.clone());
                self.run_task(&id, &root, &task);
            }
            PluginKind::Flow => self.run_plugin_flow(&title),
            PluginKind::Layout => {
                if let Some((label, text)) =
                    self.plugin_layouts().into_iter().find(|(l, _)| *l == title)
                {
                    self.open_plugin_launch_layout(&label, &text);
                }
            }
        }
    }

    fn run_plugin_flow(&mut self, title: &str) {
        let Some(file) = self.plugin_flow_files().into_iter().find(|file| {
            file.plugin
                .as_ref()
                .is_some_and(|(id, name)| label(id, name) == title)
        }) else {
            return;
        };
        let Some(project) = self.selected_project() else {
            self.info = Some("Select a local project, then run a flow.".into());
            return;
        };
        let loaded = crate::flows::LoadedFlows {
            project: project.id.clone(),
            root: project.path.clone(),
            files: vec![file.clone()],
        };
        self.request_flow_run(&loaded, &file.file, &file.inputs);
    }
}
