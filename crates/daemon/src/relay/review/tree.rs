//! File tree, file name search and read-only preview.
use super::run::{Repo, is_private_path, open_regular, read_limited, truncate};
use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use std::path::PathBuf;
use terminator_relay_proto::review::{
    MAX_FILES, MAX_IMAGE_BYTES, MAX_SEARCH, MAX_TEXT, Payload, Preview, TreeEntry,
};

struct Candidate {
    name: String,
    child: String,
    directory: bool,
    bytes: Option<u64>,
}

/// Lists one directory of the project, directories first.
pub(super) fn tree(repo: &Repo, path: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    let path = path.as_str();
    if is_private_path(path) || (!path.is_empty() && repo.ignored(path)?) {
        bail!("Path is not available");
    }
    let directory = project_dir(repo, path)?;
    let mut candidates = Vec::new();
    let mut truncated = false;
    for entry in std::fs::read_dir(&directory)? {
        let Ok(entry) = entry else {
            continue;
        };
        if candidates.len() >= MAX_FILES {
            truncated = true;
            break;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.eq_ignore_ascii_case(".git")
            || name.contains('/')
            || name.chars().any(char::is_control)
        {
            continue;
        }
        let child = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}/{name}")
        };
        if terminator_core::remote::validate_relative(&child).is_err() || is_private_path(&child) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let symlink =
            std::fs::symlink_metadata(entry.path()).is_ok_and(|meta| meta.file_type().is_symlink());
        candidates.push(Candidate {
            name,
            child,
            directory: !symlink && meta.is_dir(),
            bytes: (!symlink && meta.is_file()).then_some(meta.len()),
        });
    }
    let children: Vec<String> = candidates.iter().map(|entry| entry.child.clone()).collect();
    let ignored = repo.ignored_set(&children)?;
    let mut entries: Vec<TreeEntry> = candidates
        .into_iter()
        .filter(|entry| !ignored.contains(&entry.child))
        .map(|entry| TreeEntry {
            name: entry.name,
            path: entry.child,
            directory: entry.directory,
            bytes: entry.bytes,
        })
        .collect();
    entries.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Payload::Tree {
        path: path.to_owned(),
        entries,
        truncated,
    })
}

fn project_dir(repo: &Repo, path: &str) -> Result<PathBuf> {
    if path.is_empty() {
        return Ok(repo.project_root.clone());
    }
    let disk = repo.disk_path(path)?;
    let actual = disk
        .canonicalize()
        .with_context(|| format!("Folder not found: {path}"))?;
    if !actual.starts_with(&repo.project_root) {
        bail!("Path resolves outside the project folder");
    }
    if !actual.is_dir() {
        bail!("Not a folder: {path}");
    }
    Ok(actual)
}

/// Finds files whose project-relative path contains `query` (case-insensitive).
pub(super) fn search(repo: &Repo, query: &str) -> Result<Payload> {
    let needle = query.to_lowercase();
    let bytes = git_optional_bytes(repo)?;
    let fields = super::run::nul_fields(&bytes);
    let mut paths: Vec<String> = Vec::new();
    for raw in fields {
        let relative = if repo.prefix.is_empty() {
            raw
        } else {
            let Some(rest) = raw.strip_prefix(&repo.prefix) else {
                continue;
            };
            rest.to_owned()
        };
        if terminator_core::remote::validate_relative(&relative).is_err()
            || super::run::is_git_meta(&relative)
            || is_private_path(&relative)
        {
            continue;
        }
        if !relative.to_lowercase().contains(&needle) {
            continue;
        }
        paths.push(relative);
    }
    let ignored = repo.ignored_set(&paths)?;
    paths.retain(|path| !ignored.contains(path));
    paths.sort();
    let truncated = paths.len() > MAX_SEARCH;
    paths.truncate(MAX_SEARCH);
    Ok(Payload::Search {
        query: query.to_owned(),
        paths,
        truncated,
    })
}

fn git_optional_bytes(repo: &Repo) -> Result<Vec<u8>> {
    repo.git(
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
        ],
        1024 * 1024,
    )
}

/// Reads a file for the phone. Text is cut at [`MAX_TEXT`]; small images
/// come as base64; other files are marked binary. A non-empty `rev` (a full
/// commit hash, checked at decode) reads the file as it was at that commit.
pub(super) fn preview(repo: &Repo, path: &str, rev: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    if path.is_empty() {
        bail!("Not a file");
    }
    let path = path.as_str();
    if is_private_path(path) || repo.ignored(path)? {
        bail!("Path is not available");
    }
    if !rev.is_empty() {
        return super::revision::preview_at(repo, path, rev);
    }
    let disk = repo.disk_path(path)?;
    let (mut file, meta) = open_regular(&disk, path)?;
    let bytes = meta.len();
    let media = media_type(path);
    let limit = if media.is_some() {
        if bytes > MAX_IMAGE_BYTES as u64 {
            return Ok(build_preview(path, bytes, None, None));
        }
        MAX_IMAGE_BYTES
    } else {
        MAX_TEXT
    };
    let data = read_limited(&mut file, limit, repo.deadline_ms)?;
    Ok(build_preview(path, bytes, Some(&data), None))
}

/// Builds one preview from the first bytes of a file of `bytes` total size.
/// `data` is `None` for an image too large to send; `rev` is echoed.
pub(super) fn build_preview(
    path: &str,
    bytes: u64,
    data: Option<&[u8]>,
    rev: Option<&str>,
) -> Payload {
    let mut preview = Preview {
        path: path.to_owned(),
        text: String::new(),
        binary: true,
        truncated: true,
        bytes,
        base64: None,
        media_type: None,
        rev: rev.map(str::to_owned),
    };
    if let Some(media_type) = media_type(path) {
        preview.media_type = Some(media_type.to_owned());
        if let Some(data) = data
            && data.len() <= MAX_IMAGE_BYTES
            && bytes <= MAX_IMAGE_BYTES as u64
        {
            preview.truncated = false;
            preview.base64 = Some(B64.encode(data));
        }
        return Payload::Preview { preview };
    }
    let data = data.unwrap_or_default();
    let data = data.get(..MAX_TEXT).unwrap_or(data);
    preview.truncated = bytes > data.len() as u64;
    // A character cut at the end of the read is not binary.
    let invalid = std::str::from_utf8(data).is_err_and(|error| error.error_len().is_some());
    if data.contains(&0) || invalid {
        return Payload::Preview { preview };
    }
    let text = String::from_utf8_lossy(data);
    let (text, cut) = truncate(&text, MAX_TEXT);
    preview.text = text;
    preview.binary = false;
    preview.truncated |= cut;
    Payload::Preview { preview }
}

pub(super) fn media_type(path: &str) -> Option<&'static str> {
    let ext = path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())?;
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "heic" | "heif" => Some("image/heic"),
        _ => None,
    }
}
