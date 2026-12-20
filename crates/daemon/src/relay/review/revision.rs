//! Read-only preview of a file as it was at one commit.
use super::run::{Repo, nul_fields, resolve_commit};
use super::tree::{build_preview, media_type};
use anyhow::{Result, bail};
use terminator_relay_proto::review::{MAX_IMAGE_BYTES, Payload, is_full_hash};

/// Largest blob read for a preview at a commit. Git cannot stop after a
/// prefix, so the whole blob is read and then cut like a working file.
const MAX_BLOB: usize = 1024 * 1024;

/// One `git ls-tree -l` entry.
struct Entry {
    mode: String,
    kind: String,
    object: String,
    size: Option<u64>,
}

/// Reads the project-relative `path` (already checked for private and
/// ignored paths) at the full commit hash `rev`.
pub(super) fn preview_at(repo: &Repo, path: &str, rev: &str) -> Result<Payload> {
    if !is_full_hash(rev) || resolve_commit(repo, rev)? != rev {
        bail!("No matching commit");
    }
    let entry = tree_entry(repo, path, rev)?;
    if entry.kind != "blob" || !matches!(entry.mode.as_str(), "100644" | "100755") {
        bail!("Not a regular file");
    }
    let Some(size) = entry.size else {
        bail!("Not a regular file");
    };
    if media_type(path).is_some() && size > MAX_IMAGE_BYTES as u64 {
        return Ok(build_preview(path, size, None, Some(rev)));
    }
    if size > MAX_BLOB as u64 {
        bail!("File is too large to preview on the phone");
    }
    let data = repo.git(&["cat-file", "blob", &entry.object], MAX_BLOB)?;
    Ok(build_preview(path, size, Some(&data), Some(rev)))
}

fn tree_entry(repo: &Repo, path: &str, rev: &str) -> Result<Entry> {
    let git_path = repo.git_path(path);
    let output = repo.git(
        &[
            "ls-tree",
            "-z",
            "-l",
            "--full-tree",
            "--end-of-options",
            rev,
            "--",
            &git_path,
        ],
        64 * 1024,
    )?;
    for record in nul_fields(&output) {
        let Some((meta, name)) = record.split_once('\t') else {
            continue;
        };
        if name != git_path {
            continue;
        }
        let mut fields = meta.split_whitespace();
        let (Some(mode), Some(kind), Some(object), Some(size)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if !is_full_hash(object) {
            bail!("Not a regular file");
        }
        return Ok(Entry {
            mode: mode.to_owned(),
            kind: kind.to_owned(),
            object: object.to_owned(),
            size: size.parse().ok(),
        });
    }
    bail!("File not found at that commit")
}
