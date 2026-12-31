//! Managed hook configuration. New hooks install only on explicit user
//! action; already installed hook files are refreshed when their managed
//! content differs from the current build.
#![forbid(unsafe_code)]

pub type Result<T> = std::result::Result<T, Error>;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use terminator_core::{
    AgentState, HookEvent, PROTOCOL_VERSION, Paths, Resume, atomic_write, id, quote,
};
pub const AGENTS: [&str; 11] = [
    "claude", "codex", "opencode", "muse", "grok", "cursor", "gemini", "copilot", "droid", "qwen",
    "connor",
];
const MARKER: &str = "terminator-managed:v1";
pub fn config_path(home: &Path, kind: &str) -> Result<PathBuf> {
    Ok(home.join(match kind {
        "claude" => ".claude/settings.json",
        "codex" => ".codex/config.toml",
        "opencode" => ".config/opencode/plugins/terminator.js",
        "muse" => ".muse/hooks.json",
        "grok" => ".grok/hooks/terminator.json",
        "cursor" => ".cursor/hooks.json",
        "gemini" => ".gemini/settings.json",
        "copilot" => ".copilot/hooks/terminator.json",
        "droid" => ".factory/settings.json",
        "qwen" => ".qwen/settings.json",
        "connor" => ".connor/settings.jsonc",
        _ => {
            return Err(Error::UnknownIntegration {
                kind: kind.to_owned(),
            });
        }
    }))
}
#[must_use]
pub fn installed(home: &Path, kind: &str) -> bool {
    let mut paths = Vec::new();
    if let Ok(path) = config_path(home, kind) {
        paths.push(path);
    }
    if kind == "muse" {
        paths.push(muse_settings_path(home));
    }
    paths
        .iter()
        .any(|path| fs::read_to_string(path).is_ok_and(|text| text.contains(MARKER)))
}

/// Settings hover path. Muse Code 1.4 reads user hooks from this file.
#[must_use]
pub fn settings_path(home: &Path, kind: &str) -> PathBuf {
    if kind == "muse" {
        muse_settings_path(home)
    } else {
        config_path(home, kind).unwrap_or_else(|_| home.to_path_buf())
    }
}

fn muse_settings_path(home: &Path) -> PathBuf {
    home.join(".config/muse/settings.json")
}

/// Cursor lifecycle hooks. Permission hooks (`preToolUse`, `beforeShellExecution`,
/// `beforeMCPExecution`, `beforeReadFile`, `subagentStart`) are omitted: exit 0
/// with a body that fails their schema blocks the action.
fn cursor_hook_events() -> &'static [(&'static str, &'static str)] {
    &[
        ("sessionStart", "{}"),
        ("beforeSubmitPrompt", "{\"continue\":true}"),
        ("postToolUse", "{}"),
        ("postToolUseFailure", "{}"),
        ("afterAgentResponse", "{}"),
        ("stop", "{}"),
        ("sessionEnd", "{}"),
    ]
}

fn muse_hook_events() -> &'static [&'static str] {
    &[
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "Stop",
        "SubagentStart",
        "SubagentStop",
        "SessionEnd",
    ]
}
pub struct InstallInput<'a> {
    pub home: &'a Path,
    pub kind: &'a str,
    pub helper: &'a Path,
    pub remove: bool,
}

pub fn install(input: InstallInput<'_>) -> Result<PathBuf> {
    let InstallInput {
        home,
        kind,
        helper,
        remove,
    } = input;
    install_at(InstallAtInput {
        home,
        kind,
        helper,
        remove,
        paths: &Paths::discover()?,
    })
}
pub struct InstallAtInput<'a> {
    pub home: &'a Path,
    pub kind: &'a str,
    pub helper: &'a Path,
    pub remove: bool,
    pub paths: &'a Paths,
}

pub fn install_at(input: InstallAtInput<'_>) -> Result<PathBuf> {
    Ok(install_with_changes(input)?.0)
}

/// Re-applies the managed hook configuration to every agent that already
/// has Terminator hooks installed, so a new app version repairs old hook
/// commands and plugins. Unchanged files are not rewritten, and each changed
/// file keeps a backup of its previous content.
#[derive(Default)]
pub struct UpdatedHooks {
    pub kinds: Vec<&'static str>,
    pub errors: Vec<String>,
}

pub fn update_installed(home: &Path, helper: &Path, paths: &Paths) -> UpdatedHooks {
    let mut result = UpdatedHooks::default();
    if !helper.is_file() {
        result
            .errors
            .push(format!("helper not found: {}", helper.display()));
        return result;
    }
    let helper_text = helper.to_string_lossy().into_owned();
    let data_text = paths.data.to_string_lossy().into_owned();
    let runtime_text = paths.runtime.to_string_lossy().into_owned();
    let contains = |text: &str, value: &str| {
        text.contains(value) || text.contains(&value.replace('\\', "\\\\"))
    };
    for kind in AGENTS {
        if !installed(home, kind) {
            continue;
        }
        let Ok(path) = config_path(home, kind) else {
            continue;
        };
        let Ok(before) = read_existing(&path) else {
            continue;
        };
        // Only refresh hooks installed by this same installation path and
        // data directory. A dev build, a moved app or an isolated fixture
        // must not rewrite the user's real agent configuration.
        if !contains(&before, &helper_text) {
            continue;
        }
        if kind != "opencode"
            && !(contains(&before, &data_text) && contains(&before, &runtime_text))
        {
            continue;
        }
        match install_with_changes(InstallAtInput {
            home,
            kind,
            helper,
            remove: false,
            paths,
        }) {
            Ok((_, true)) => result.kinds.push(kind),
            Ok((_, false)) => {}
            Err(error) => result.errors.push(format!("{kind}: {error}")),
        }
    }
    result
}

fn install_with_changes(input: InstallAtInput<'_>) -> Result<(PathBuf, bool)> {
    let InstallAtInput {
        home,
        kind,
        helper,
        remove,
        paths,
    } = input;
    let path = config_path(home, kind)?;
    let before = read_existing(&path)?;
    if path.is_symlink() {
        return Err(Error::SymlinkedConfig { path });
    }
    let invocation = format!(
        "{} event {} --data-dir {} --runtime-dir {}",
        quote(&helper.to_string_lossy()),
        kind,
        quote(&paths.data.to_string_lossy()),
        quote(&paths.runtime.to_string_lossy())
    );
    let command = format!("{invocation} # {MARKER}");
    // Connor runs hook argv without a shell, so the marker rides as one extra
    // argument that `terminator-hook event` ignores.
    let argv = vec![
        helper.to_string_lossy().into_owned(),
        "event".to_owned(),
        kind.to_owned(),
        "--data-dir".to_owned(),
        paths.data.to_string_lossy().into_owned(),
        "--runtime-dir".to_owned(),
        paths.runtime.to_string_lossy().into_owned(),
        MARKER.to_owned(),
    ];
    if remove && !before.contains(MARKER) {
        // Nothing of ours is installed: leave the file, and its backups,
        // exactly as they are.
        let settings_changed = kind == "muse" && sync_muse_settings(home, &command, remove)?;
        return Ok((path, settings_changed));
    }
    let after = Rewrite {
        path: &path,
        kind,
        before: &before,
        helper,
        invocation: &invocation,
        command: &command,
        argv: &argv,
        remove,
    }
    .after()?;
    let changed = before != after;
    if changed {
        if !before.is_empty() {
            atomic_write(&backup_path(&path), before.as_bytes())?;
        }
        if remove && kind == "opencode" {
            if path.exists() {
                fs::remove_file(&path)?;
            }
        } else if path.exists() || !(remove || after.is_empty()) {
            // Remove on a missing file is a no-op: never create a config there.
            write_config(&path, after.as_bytes())?;
        }
    }
    let settings_changed = kind == "muse" && sync_muse_settings(home, &command, remove)?;
    Ok((path, changed || settings_changed))
}

/// One agent configuration rewrite: the current text and the managed hook to
/// install, or to strip when `remove` is set.
pub(crate) struct Rewrite<'a> {
    path: &'a Path,
    kind: &'a str,
    before: &'a str,
    helper: &'a Path,
    invocation: &'a str,
    command: &'a str,
    argv: &'a [String],
    remove: bool,
}

impl Rewrite<'_> {
    /// The configuration text to write.
    fn after(&self) -> Result<String> {
        match self.kind {
            "opencode" => self.opencode(),
            "codex" => codex_config(self.before, self.command, self.remove),
            "cursor" if self.remove && self.before.trim().is_empty() => Ok(String::new()),
            "cursor" => cursor_config(self.before, self.invocation, self.remove),
            "copilot" => copilot_config(self.before, self.command, self.remove),
            "connor" => connor::connor_config(self.before, self.argv, self.remove),
            _ => json_config(self),
        }
    }

    fn opencode(&self) -> Result<String> {
        if !(self.before.is_empty() || self.before.contains(MARKER)) {
            return Err(Error::UnmanagedPlugin {
                path: self.path.to_path_buf(),
            });
        }
        Ok(if self.remove {
            String::new()
        } else {
            opencode_plugin(self.helper)
        })
    }
}

/// The file's text, or empty when it does not exist.
fn read_existing(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

/// A backup name no earlier backup uses: two installs within one second
/// must not overwrite the backup of the user's original configuration.
fn backup_path(path: &Path) -> PathBuf {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let base = format!("terminator-backup-{millis}");
    let mut candidate = path.with_extension(&base);
    let mut n = 1u32;
    while candidate.exists() {
        candidate = path.with_extension(format!("{base}-{n}"));
        n = n.saturating_add(1);
    }
    candidate
}

/// Replace an agent's configuration file, keeping the permissions the user
/// gave it instead of the private mode used for new files.
fn write_config(path: &Path, bytes: &[u8]) -> Result<()> {
    let permissions = fs::metadata(path).ok().map(|meta| meta.permissions());
    atomic_write(path, bytes)?;
    if let Some(permissions) = permissions {
        fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

mod codex;
mod connor;
mod copilot;
mod error;
mod json_hooks;
mod normalize;
mod opencode;
pub mod statusline;
use codex::codex_config;
use copilot::copilot_config;
pub use error::Error;
use json_hooks::{cursor_config, json_config, sync_muse_settings};
pub use normalize::{NormalizeInput, normalize, resume_for, usage_event};
use opencode::opencode_plugin;

#[cfg(test)]
mod agents_tests;
#[cfg(test)]
mod tests;
