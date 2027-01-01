//! Finds the file of one conversation by its exact id. Never by recency:
//! without a verified id there is no transcript. Links are not followed.
use super::Agent;
use crate::agents::conversations::{Roots, claude_dir_name, valid_id};
use std::path::{Path, PathBuf};

/// Directory entries looked at, at most, by one search.
const MAX_ENTRIES: usize = 20_000;

/// The conversation file of `id`, or `None`. `folders` are the folders the
/// agent may have started in (the project root); other Claude Code project
/// folders are checked only for the exact file name. Blocking: call it off
/// the GUI thread.
#[must_use]
pub fn locate(roots: &Roots, agent: Agent, id: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    match agent {
        Agent::Claude => claude(roots.claude_projects.as_deref()?, id, folders),
        Agent::Codex => codex(roots.codex_sessions.as_deref()?, id),
        Agent::Connor => among(
            roots.connor_repos.as_deref()?,
            &Path::new("threads").join(format!("{id}.jsonl")),
        ),
        Agent::Cursor => among(
            roots.cursor_chats.as_deref()?,
            &Path::new(id).join("store.db"),
        ),
        Agent::Grok => among(
            roots.grok_sessions.as_deref()?,
            &Path::new(id).join("chat_history.jsonl"),
        ),
    }
}

/// A file at `relative` inside one folder of `root`, with the exact id in
/// its path.
fn among(root: &Path, relative: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path().join(relative))
        .find(|path| plain_file(path))
}

fn plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

fn claude(projects: &Path, id: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    let mut forms: Vec<String> = Vec::new();
    for folder in folders {
        forms.push(folder.to_string_lossy().into_owned());
        if let Ok(real) = folder.canonicalize() {
            forms.push(real.to_string_lossy().into_owned());
        }
    }
    for form in &forms {
        let path = projects.join(claude_dir_name(form)).join(&name);
        if plain_file(&path) {
            return Some(path);
        }
    }
    // The agent may have started in a subfolder: same exact name, any
    // project folder.
    std::fs::read_dir(projects)
        .ok()?
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path().join(&name))
        .find(|path| plain_file(path))
}

fn codex(sessions: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("-{id}.jsonl");
    walkdir::WalkDir::new(sessions)
        .max_depth(4)
        .sort_by(|a, b| b.file_name().cmp(a.file_name()))
        .into_iter()
        .take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(&suffix))
        })
        .map(walkdir::DirEntry::into_path)
}
