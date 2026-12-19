//! File tree, file name search and read-only preview.
use super::run::{Repo, is_private_path, open_regular, truncate};
use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use std::io::Read;
use std::path::PathBuf;
use terminator_relay_proto::review::{
    MAX_FILES, MAX_IMAGE_BYTES, MAX_SEARCH, MAX_TEXT, Payload, Preview, TreeEntry,
};

/// Lists one directory of the project, directories first.
pub(super) fn tree(repo: &Repo, path: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    let path = path.as_str();
    if is_private_path(path) || (!path.is_empty() && repo.ignored(path)) {
        bail!("Path is not available");
    }
    let directory = project_dir(repo, path)?;
    let ignored = repo.ignored_entries(path);
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in std::fs::read_dir(&directory)? {
        let Ok(entry) = entry else {
            continue;
        };
        if entries.len() >= MAX_FILES {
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
        if !ignored.iter().any(|entry| entry == &child) {
            entries.push(TreeEntry {
                name,
                path: child,
                directory: !symlink && meta.is_dir(),
                bytes: (!symlink && meta.is_file()).then_some(meta.len()),
            });
        }
    }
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
    let mut truncated = false;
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
        if paths.len() >= MAX_SEARCH {
            truncated = true;
            break;
        }
        paths.push(relative);
    }
    paths.sort();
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
/// come as base64; other files are marked binary.
pub(super) fn preview(repo: &Repo, path: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    if path.is_empty() {
        bail!("Not a file");
    }
    let path = path.as_str();
    if is_private_path(path) || repo.ignored(path) {
        bail!("Path is not available");
    }
    let disk = repo.disk_path(path)?;
    let (mut file, meta) = open_regular(&disk, path)?;
    let bytes = meta.len();
    let media = media_type(path);
    if let Some(media_type) = media {
        if bytes <= MAX_IMAGE_BYTES as u64 {
            let mut data = Vec::new();
            file.by_ref()
                .take(MAX_IMAGE_BYTES.saturating_add(1) as u64)
                .read_to_end(&mut data)?;
            if data.len() <= MAX_IMAGE_BYTES {
                return Ok(Payload::Preview {
                    preview: Preview {
                        path: path.to_owned(),
                        text: String::new(),
                        binary: true,
                        truncated: false,
                        bytes,
                        base64: Some(B64.encode(data)),
                        media_type: Some(media_type.to_owned()),
                    },
                });
            }
        }
        return Ok(Payload::Preview {
            preview: Preview {
                path: path.to_owned(),
                text: String::new(),
                binary: true,
                truncated: true,
                bytes,
                base64: None,
                media_type: Some(media_type.to_owned()),
            },
        });
    }
    let mut data = Vec::new();
    let limit = MAX_TEXT.saturating_add(1);
    file.by_ref().take(limit as u64).read_to_end(&mut data)?;
    let binary = data.contains(&0) || std::str::from_utf8(&data).is_err();
    if binary {
        return Ok(Payload::Preview {
            preview: Preview {
                path: path.to_owned(),
                text: String::new(),
                binary: true,
                truncated: bytes > data.len() as u64,
                bytes,
                base64: None,
                media_type: None,
            },
        });
    }
    let text = String::from_utf8_lossy(&data);
    let (text, cut) = truncate(&text, MAX_TEXT);
    Ok(Payload::Preview {
        preview: Preview {
            path: path.to_owned(),
            text,
            binary: false,
            truncated: cut || bytes > data.len() as u64,
            bytes,
            base64: None,
            media_type: None,
        },
    })
}

fn media_type(path: &str) -> Option<&'static str> {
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
