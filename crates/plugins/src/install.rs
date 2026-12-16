//! Install a plugin from a local folder or `.zip` file, and remove one.
//! Only an explicit user action calls these. Nothing is downloaded, and an
//! installed plugin is never replaced: remove it first.
use crate::{PLUGIN_FILE, Plugin, load, plain_id};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Most files and folders in one plugin.
pub const MAX_ENTRIES: usize = 512;
/// Largest file in a plugin.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Largest plugin, all files together.
pub const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
/// Deepest folder in a plugin.
pub const MAX_DEPTH: usize = 8;

/// Why an install or removal was refused.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("Pick a plugin folder or a .zip file")]
    Source,
    #[error("{0}: links are not allowed in a plugin")]
    Link(String),
    #[error("{0}: the path leaves the plugin folder")]
    Unsafe(String),
    #[error(
        "The plugin is larger than the limits (512 entries, 2 MiB a file, 16 MiB in all, 8 folders deep)"
    )]
    TooLarge,
    #[error("No plugin.toml at the top of the plugin")]
    NoManifest,
    #[error("{0}")]
    Invalid(String),
    #[error("A plugin with the ID {0} is installed already; remove it first")]
    Exists(String),
    #[error("No plugin with the ID {0}")]
    Missing(String),
    #[error("Invalid .zip file: {0}")]
    Zip(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// What a copy or extract may still take.
pub(crate) struct Budget {
    entries: usize,
    bytes: u64,
}

impl Budget {
    pub(crate) fn new() -> Self {
        Self {
            entries: MAX_ENTRIES,
            bytes: MAX_TOTAL_BYTES,
        }
    }

    pub(crate) fn entry(&mut self) -> Result<(), InstallError> {
        self.entries = self.entries.checked_sub(1).ok_or(InstallError::TooLarge)?;
        Ok(())
    }

    /// Copy at most the file and total limits from `from` into a new file
    /// `to`; more is an error.
    pub(crate) fn write(&mut self, from: &mut dyn Read, to: &Path) -> Result<(), InstallError> {
        self.entry()?;
        let limit = MAX_FILE_BYTES.min(self.bytes);
        let mut file = OpenOptions::new().write(true).create_new(true).open(to)?;
        let written = std::io::copy(&mut from.take(limit.saturating_add(1)), &mut file)?;
        if written > limit {
            return Err(InstallError::TooLarge);
        }
        file.flush()?;
        self.bytes = self.bytes.saturating_sub(written);
        Ok(())
    }
}

/// A staging folder in the plugin folder, removed when dropped.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Install the plugin at `source` (a folder or a `.zip` file) into
/// `plugins/<id>`. Blocking: call it off the GUI thread.
pub fn install(source: &Path, plugins: &Path) -> Result<Plugin, InstallError> {
    let meta = fs::symlink_metadata(source).map_err(|_| InstallError::Source)?;
    let zip = source
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if meta.file_type().is_symlink() {
        return Err(InstallError::Link(source.display().to_string()));
    }
    fs::create_dir_all(plugins)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let staging = Staging(plugins.join(format!(".install-{}-{nanos}", std::process::id())));
    let unpacked = staging.0.join("unpacked");
    fs::create_dir_all(&unpacked)?;
    let mut budget = Budget::new();
    if meta.is_dir() {
        copy_tree(source, &unpacked, 0, &mut budget)?;
    } else if meta.is_file() && zip {
        crate::zip_extract::extract(source, &unpacked, &mut budget)?;
    } else {
        return Err(InstallError::Source);
    }
    let root = manifest_root(&unpacked)?;
    // Checked under its ID, so the folder name test applies as installed.
    let text = fs::read_to_string(root.join(PLUGIN_FILE))?;
    let id = crate::Manifest::parse(&text)
        .map_err(|e| InstallError::Invalid(e.to_string()))?
        .id;
    let named = staging.0.join(&id);
    fs::rename(&root, &named)?;
    let root = named;
    let plugin = load(&root);
    let loaded = plugin
        .loaded
        .as_ref()
        .map_err(|e| InstallError::Invalid(e.clone()))?;
    let id = loaded.manifest.id.clone();
    let target = plugins.join(&id);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(InstallError::Exists(id));
    }
    fs::rename(&root, &target)?;
    Ok(load(&target))
}

/// The folder with `plugin.toml`: the top, or its only folder (a zip of
/// the plugin folder).
fn manifest_root(dir: &Path) -> Result<PathBuf, InstallError> {
    if dir.join(PLUGIN_FILE).is_file() {
        return Ok(dir.to_path_buf());
    }
    let entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    match entries.as_slice() {
        [only] if only.is_dir() && only.join(PLUGIN_FILE).is_file() => Ok(only.clone()),
        _ => Err(InstallError::NoManifest),
    }
}

fn copy_tree(
    from: &Path,
    to: &Path,
    depth: usize,
    budget: &mut Budget,
) -> Result<(), InstallError> {
    if depth > MAX_DEPTH {
        return Err(InstallError::TooLarge);
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_symlink() {
            return Err(InstallError::Link(path.display().to_string()));
        } else if kind.is_dir() {
            budget.entry()?;
            fs::create_dir(&target)?;
            copy_tree(&path, &target, depth.saturating_add(1), budget)?;
        } else if kind.is_file() {
            budget.write(&mut fs::File::open(&path)?, &target)?;
        } else {
            return Err(InstallError::Unsafe(path.display().to_string()));
        }
    }
    Ok(())
}

/// Remove the installed plugin `id`: its folder only, never a link.
/// Blocking: call it off the GUI thread.
pub fn remove(plugins: &Path, id: &str) -> Result<(), InstallError> {
    if !plain_id(id) {
        return Err(InstallError::Missing(id.to_owned()));
    }
    let dir = plugins.join(id);
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => Ok(fs::remove_dir_all(&dir)?),
        Ok(_) => Err(InstallError::Link(dir.display().to_string())),
        Err(_) => Err(InstallError::Missing(id.to_owned())),
    }
}
