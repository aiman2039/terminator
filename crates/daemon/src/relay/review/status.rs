//! Summary, changes and unified diff for one local project.
use super::run::{Repo, is_private_path, open_regular, read_limited, truncate};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use terminator_relay_proto::review::{
    Change, Chip, MAX_FILES, MAX_LINE, MAX_TEXT, Payload, Scope, Summary,
};

/// A dirty check would start `git status` in each submodule, which obeys the
/// commands in that submodule's own configuration. A moved commit still shows.
const SUBMODULES: &str = "--ignore-submodules=dirty";

/// Builds the review summary: branch, counts and known chips.
pub(super) fn summary(
    repo: &Repo,
    project: &str,
    name: &str,
    pr_metadata: bool,
) -> Result<Payload> {
    let branch = branch_name(repo);
    let head = head_short(repo);
    let base = base_commit(repo);
    let unstaged = changes_for(repo, Scope::Unstaged)?.0.len();
    let staged = changes_for(repo, Scope::Staged)?.0.len();
    let branch_changes = changes_for(repo, Scope::Branch)?.0.len();
    let chips: Vec<Chip> = super::chips::for_summary(repo, pr_metadata);
    Ok(Payload::Summary {
        summary: Summary {
            project: project.to_owned(),
            name: name.to_owned(),
            remote: false,
            branch,
            head,
            base: base.as_deref().map(short_hash),
            unstaged: u32::try_from(unstaged).unwrap_or(u32::MAX),
            staged: u32::try_from(staged).unwrap_or(u32::MAX),
            branch_changes: u32::try_from(branch_changes).unwrap_or(u32::MAX),
            chips,
        },
    })
}

pub(super) fn changes(repo: &Repo, scope: Scope) -> Result<Payload> {
    let (mut list, truncated) = changes_for(repo, scope)?;
    if list.len() > MAX_FILES {
        list.truncate(MAX_FILES);
    }
    Ok(Payload::Changes {
        scope,
        changes: list,
        truncated,
    })
}

fn changes_for(repo: &Repo, scope: Scope) -> Result<(Vec<Change>, bool)> {
    let mut truncated = false;
    let (raw_changes, stats) = match scope {
        Scope::Unstaged => {
            let output = repo.git(
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    SUBMODULES,
                    "--",
                    ".",
                ],
                1024 * 1024,
            )?;
            let parsed: Vec<(String, String)> = parse_porcelain(repo, &output)
                .into_iter()
                .filter(|(_, status)| {
                    status == "??" || status.as_bytes().get(1).is_some_and(|byte| *byte != b' ')
                })
                .collect();
            let stats = numstat(repo, &["diff", "--numstat", "-z", SUBMODULES, "--"])?;
            (parsed, stats)
        }
        Scope::Staged => {
            let output = repo.git(
                &[
                    "diff",
                    "--cached",
                    "--name-status",
                    "-z",
                    "--find-renames",
                    "--",
                ],
                1024 * 1024,
            )?;
            let parsed = parse_name_status(repo, &output);
            let stats = numstat(repo, &["diff", "--cached", "--numstat", "-z", "--"])?;
            (parsed, stats)
        }
        Scope::Branch => {
            let Some(base) = base_commit(repo) else {
                return Ok((Vec::new(), false));
            };
            let spec = format!("{base}...HEAD");
            let output = repo.git(
                &["diff", "--name-status", "-z", "--find-renames", &spec, "--"],
                1024 * 1024,
            )?;
            let parsed = parse_name_status(repo, &output);
            let stats = numstat(repo, &["diff", "--numstat", "-z", &spec, "--"])?;
            (parsed, stats)
        }
    };
    let mut list: Vec<Change> = raw_changes
        .into_iter()
        .map(|(path, status)| {
            let (added, deleted) = stats.get(&path).copied().unwrap_or((None, None));
            Change {
                path,
                status,
                added,
                deleted,
            }
        })
        .collect();
    let paths: Vec<String> = list.iter().map(|change| change.path.clone()).collect();
    let ignored = repo.ignored_set(&paths)?;
    list.retain(|change| !ignored.contains(&change.path));
    if list.len() > MAX_FILES {
        truncated = true;
    }
    list.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((list, truncated))
}

/// Parses porcelain v1 `-z` output relative to the project folder.
fn parse_porcelain(repo: &Repo, raw: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut parts = raw.split(|byte| *byte == 0);
    while let Some(part) = parts.next() {
        if part.len() < 4 {
            continue;
        }
        let (Some(status_bytes), Some(path_bytes)) = (part.get(..2), part.get(3..)) else {
            continue;
        };
        let status = String::from_utf8_lossy(status_bytes).into_owned();
        let path = String::from_utf8_lossy(path_bytes).into_owned();
        if status.contains(['R', 'C']) {
            let _ = parts.next();
        }
        if let Some(path) = strip_project(repo, &path) {
            out.push((path, status));
        }
    }
    out
}

/// Parses `git diff --name-status -z`; renames keep the destination path.
pub(super) fn parse_name_status(repo: &Repo, raw: &[u8]) -> Vec<(String, String)> {
    let mut fields = raw.split(|byte| *byte == 0).filter(|part| !part.is_empty());
    let mut out = Vec::new();
    while let Some(status) = fields.next() {
        let status = String::from_utf8_lossy(status).trim().to_owned();
        let Some(first) = fields.next() else {
            break;
        };
        let path = if status.starts_with('R') || status.starts_with('C') {
            fields.next().unwrap_or(first)
        } else {
            first
        };
        let path = String::from_utf8_lossy(path).into_owned();
        if let Some(path) = strip_project(repo, &path) {
            out.push((path, status));
        }
    }
    out
}

fn strip_project(repo: &Repo, path: &str) -> Option<String> {
    let relative = if repo.prefix.is_empty() {
        path
    } else {
        path.strip_prefix(&repo.prefix)?
    };
    terminator_core::remote::validate_relative(relative).ok()?;
    if is_private_path(relative) {
        return None;
    }
    Some(relative.to_owned())
}

type StatMap = HashMap<String, (Option<u32>, Option<u32>)>;

fn numstat(repo: &Repo, args: &[&str]) -> Result<StatMap> {
    let bytes = repo.git(args, 1024 * 1024)?;
    let mut stats = StatMap::new();
    let mut parts = bytes.split(|byte| *byte == 0);
    while let Some(part) = parts.next() {
        if part.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(part);
        let mut fields = text.splitn(3, '\t');
        let added = fields.next().unwrap_or("").parse::<u32>().ok();
        let deleted = fields.next().unwrap_or("").parse::<u32>().ok();
        let rest = fields.next().unwrap_or("");
        let path = if rest.is_empty() {
            let Some(_old) = parts.next() else {
                continue;
            };
            let Some(new) = parts.next() else {
                continue;
            };
            String::from_utf8_lossy(new).into_owned()
        } else {
            rest.to_owned()
        };
        if let Some(path) = strip_project(repo, &path) {
            stats.insert(path, (added, deleted));
        }
    }
    Ok(stats)
}

fn branch_name(repo: &Repo) -> String {
    let text = repo.git_optional(&["symbolic-ref", "--short", "--quiet", "HEAD"], 4096);
    let name = text.trim();
    if name.is_empty() {
        "Detached HEAD".into()
    } else {
        name.chars().take(120).collect()
    }
}

fn head_short(repo: &Repo) -> Option<String> {
    let hash = repo.git_optional(&["rev-parse", "--verify", "--quiet", "HEAD"], 4096);
    (hash.trim().len() >= 8).then(|| short_hash(hash.trim()))
}

fn short_hash(hash: &str) -> String {
    hash.chars().take(8).collect()
}

fn resolve_ref(repo: &Repo, reference: &str) -> Option<String> {
    let spec = format!("{reference}^{{commit}}");
    let out = repo.git_optional(
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
        4096,
    );
    let hash = out.trim();
    let valid =
        (40..=64).contains(&hash.len()) && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    valid.then(|| hash.to_owned())
}

/// Merge base of HEAD and the branch's upstream, else `origin/HEAD`,
/// `origin/main`, `origin/master`, `main` or `master`. None when there is
/// no common base.
pub(super) fn base_commit(repo: &Repo) -> Option<String> {
    let mut candidates: Vec<String> = vec!["@{upstream}".into()];
    let origin_head = repo.git_optional(
        &[
            "symbolic-ref",
            "--short",
            "--quiet",
            "refs/remotes/origin/HEAD",
        ],
        4096,
    );
    let origin_head = origin_head.trim().to_owned();
    if !origin_head.is_empty() {
        candidates.push(origin_head);
    }
    for name in ["origin/main", "origin/master", "main", "master"] {
        candidates.push(name.to_owned());
    }
    for candidate in candidates {
        let Some(other) = resolve_ref(repo, &candidate) else {
            continue;
        };
        let out = repo.git_optional(&["merge-base", "HEAD", &other], 4096);
        let base = out.trim();
        let valid =
            (40..=64).contains(&base.len()) && base.bytes().all(|byte| byte.is_ascii_hexdigit());
        if valid {
            return Some(base.to_owned());
        }
    }
    None
}

/// Unified diff of one path in the requested scope.
pub(super) fn diff(repo: &Repo, scope: Scope, path: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    if path.is_empty() {
        bail!("Path is outside the project folder");
    }
    let path = path.as_str();
    if is_private_path(path) || repo.ignored(path)? {
        bail!("Path is not available");
    }
    let (raw, binary) = raw_diff(repo, scope, path)?;
    let (added, deleted) = diff_counts(&raw);
    let (mut unified, truncated) = truncate(&raw, MAX_TEXT);
    if truncated {
        unified = cut_last_line(&unified);
    }
    // Keep any single line bounded so JSON escaping cannot overflow a frame.
    let unified = limit_lines(&unified);
    Ok(Payload::Diff {
        path: path.to_owned(),
        scope,
        unified,
        truncated,
        binary,
        added,
        deleted,
    })
}

fn raw_diff(repo: &Repo, scope: Scope, path: &str) -> Result<(String, bool)> {
    let git_path = repo.git_path(path);
    let output = match scope {
        Scope::Unstaged => {
            let status = changes_for(repo, Scope::Unstaged)?
                .0
                .into_iter()
                .find(|change| change.path == path)
                .with_context(|| "This file has no uncommitted changes; refresh.")?;
            if status.status == "??" {
                return Ok((synthetic_untracked(repo, path)?, false));
            }
            repo.git(
                &[
                    "diff",
                    SUBMODULES,
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--",
                    &git_path,
                ],
                MAX_TEXT * 4,
            )?
        }
        Scope::Staged => {
            let list = changes_for(repo, Scope::Staged)?.0;
            if !list.iter().any(|change| change.path == path) {
                bail!("This file has no staged changes; refresh.");
            }
            repo.git(
                &[
                    "diff",
                    "--cached",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--",
                    &git_path,
                ],
                MAX_TEXT * 4,
            )?
        }
        Scope::Branch => {
            let base = base_commit(repo).context("No base branch for comparison")?;
            let spec = format!("{base}...HEAD");
            repo.git(
                &[
                    "diff",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    &spec,
                    "--",
                    &git_path,
                ],
                MAX_TEXT * 4,
            )?
        }
    };
    let binary = looks_binary(&output);
    Ok((String::from_utf8_lossy(&output).into_owned(), binary))
}

fn synthetic_untracked(repo: &Repo, path: &str) -> Result<String> {
    if is_private_path(path) || repo.ignored(path)? {
        bail!("Path is not available");
    }
    let disk = repo.disk_path(path)?;
    let (mut file, meta) = open_regular(&disk, path)?;
    let limit = MAX_TEXT.saturating_mul(2);
    if meta.len() > limit as u64 {
        bail!("File is too large to preview on the phone");
    }
    let bytes = read_limited(&mut file, limit, repo.deadline_ms)?;
    if bytes.len() > limit {
        bail!("File is too large to preview on the phone");
    }
    if looks_binary(&bytes) {
        return Ok(String::new());
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut out = format!("--- /dev/null\n+++ b/{path}\n");
    for line in text.lines() {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

pub(super) fn looks_binary(bytes: &[u8]) -> bool {
    bytes.contains(&0) || String::from_utf8_lossy(bytes).contains("Binary files ")
}

fn diff_counts(text: &str) -> (u32, u32) {
    let mut added = 0u32;
    let mut deleted = 0u32;
    for line in text.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            added = added.saturating_add(1);
        } else if line.starts_with('-') && !line.starts_with("---") {
            deleted = deleted.saturating_add(1);
        }
    }
    (added, deleted)
}

pub(super) fn cut_last_line(text: &str) -> String {
    text.rfind('\n')
        .and_then(|index| text.get(..=index))
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn limit_lines(text: &str) -> String {
    text.lines()
        .map(|line| truncate(line, MAX_LINE).0)
        .collect::<Vec<_>>()
        .join("\n")
}
