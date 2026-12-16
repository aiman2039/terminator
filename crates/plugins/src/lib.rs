//! Data-only plugins (`$config/plugins/<id>/plugin.toml`): themes, tasks,
//! flows and launch layouts in the formats of the user's own files.
//!
//! A plugin has no code of its own. This crate only reads files: it never
//! starts a process, opens a network connection or downloads anything.
//! A plugin is installed only on an explicit action (a picked local folder
//! or `.zip`), never replaced, and is off until the user enables it after
//! seeing every command it holds. The enabled state is the plugin's
//! fingerprint in `ui-preferences.json`: a changed plugin is off again.
#![forbid(unsafe_code)]
mod contents;
mod install;
mod manifest;
mod theme;
mod zip_extract;

pub use contents::{CommandLine, Contents, Layout, PluginFlow, Task, Theme};
pub use install::{
    InstallError, MAX_DEPTH, MAX_ENTRIES, MAX_FILE_BYTES, MAX_TOTAL_BYTES, install, remove,
};
pub use manifest::{API_VERSION, Contributes, Manifest, ManifestError, plain_id};

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The manifest file name in a plugin folder.
pub const PLUGIN_FILE: &str = "plugin.toml";
/// The plugins folder name, next to `config.toml`.
pub const DIR_NAME: &str = "plugins";
/// The `ui-preferences.json` key of enabled plugins (ID: fingerprint).
pub const ENABLED_KEY: &str = "enabled_plugins";

/// The plugins folder for the `config.toml` at `config`.
pub fn plugins_dir(config: &Path) -> Option<PathBuf> {
    Some(config.parent()?.join(DIR_NAME))
}

/// A checked plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub manifest: Manifest,
    pub contents: Contents,
    /// SHA-256 of the manifest and every contributed file.
    pub fingerprint: String,
}

/// One plugin folder: checked, or why it is refused (then it stays off).
#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    pub dir: PathBuf,
    /// The folder name, which must be the plugin ID.
    pub folder: String,
    pub loaded: Result<Loaded, String>,
}

impl Plugin {
    /// On: checked, and enabled with this exact content.
    pub fn enabled(&self, enabled: &BTreeMap<String, String>) -> bool {
        self.loaded
            .as_ref()
            .is_ok_and(|loaded| enabled.get(&self.folder) == Some(&loaded.fingerprint))
    }
}

/// The label of a plugin contribution in lists: `plugin-id: name`.
pub fn label(id: &str, name: &str) -> String {
    format!("{id}: {name}")
}

/// The flow file name that a run of plugin flow `name` records: one plain
/// word, apart from the project's own flow names in practice.
pub fn flow_file(id: &str, name: &str) -> String {
    format!("{id}--{name}")
}

/// Read and check the plugin in `dir`. Blocking.
pub fn load(dir: &Path) -> Plugin {
    let folder = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Plugin {
        dir: dir.to_path_buf(),
        loaded: check(dir, &folder),
        folder,
    }
}

fn check(dir: &Path, folder: &str) -> Result<Loaded, String> {
    if std::fs::symlink_metadata(dir)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("The plugin folder is a link".into());
    }
    let mut hash = Sha256::new();
    let text = contents::read_inside(dir, PLUGIN_FILE)?;
    hash.update(text.as_bytes());
    let manifest = Manifest::parse(&text).map_err(|e| e.to_string())?;
    if manifest.id != folder {
        return Err(format!(
            "The folder name {folder:?} must be the plugin ID {:?}",
            manifest.id
        ));
    }
    let mut read = |rel: &str| {
        let text = contents::read_inside(dir, rel)?;
        hash.update([0]);
        hash.update(rel.as_bytes());
        hash.update([0]);
        hash.update(text.as_bytes());
        Ok(text)
    };
    let contents = contents::load(&manifest.contributes, &mut read)?;
    let fingerprint = hash
        .finalize()
        .iter()
        .fold(String::new(), |mut text, byte| {
            use std::fmt::Write;
            let _ = write!(text, "{byte:02x}");
            text
        });
    Ok(Loaded {
        manifest,
        contents,
        fingerprint,
    })
}

/// Every plugin folder in `plugins`, by ID. A missing folder gives none.
/// Blocking: call it off the GUI thread.
pub fn load_all(plugins: &Path) -> Vec<Plugin> {
    let mut list: Vec<Plugin> = std::fs::read_dir(plugins)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| load(&entry.path()))
        .collect();
    list.sort_by(|a, b| a.folder.cmp(&b.folder));
    list
}

/// The enabled plugins that the GUI saved (ID: fingerprint). Blocking.
pub fn enabled(data: &Path) -> BTreeMap<String, String> {
    let file = data.join(terminator_core::ui_preferences::FILE);
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| serde_json::from_value(value.get(ENABLED_KEY)?.clone()).ok())
        .unwrap_or_default()
}

/// Flow `name` of the enabled plugin `id`, for the flow runner. Blocking.
pub fn enabled_flow(
    plugins: &Path,
    data: &Path,
    (id, name): (&str, &str),
) -> Result<terminator_core::flow::Flow, String> {
    if !plain_id(id) {
        return Err(format!("No plugin with the ID {id}"));
    }
    let plugin = load(&plugins.join(id));
    if !plugin.enabled(&enabled(data)) {
        return Err(format!(
            "The plugin {id} is not enabled, or it changed since it was enabled"
        ));
    }
    plugin
        .loaded?
        .contents
        .flows
        .into_iter()
        .find(|flow| flow.name == name)
        .map(|flow| flow.flow)
        .ok_or_else(|| format!("The plugin {id} has no flow {name}"))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod zip_tests;
