//! Sanitize review payload strings, paths and row counts.
//!
//! Result path rows are never cut: a row with a control character, a `.git`
//! component or a path longer than [`MAX_RESULT_PATH`] is dropped and the
//! answer sets `truncated`. Top-level paths are already validated requests.
use super::chips::clean_http_url;
use super::run::{is_git_meta, truncate};
use terminator_relay_proto::review::{
    Change, Chip, MAX_BLAME_LINES, MAX_CHIPS, MAX_COMMIT_FILES, MAX_FILES, MAX_HISTORY, MAX_LINE,
    MAX_PATH, MAX_RESULT_PATH, MAX_SEARCH, MAX_TEXT, Payload,
};

/// One-line text with controls replaced by spaces and a character limit.
pub(super) fn line(text: &str, max_chars: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max_chars)
        .collect()
}

/// Multi-line text: controls except newline and tab become spaces.
pub(super) fn block(text: &str, max_bytes: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    truncate(&clean, max_bytes).0
}

fn valid_result_path(path: &str) -> bool {
    !path.is_empty()
        && path.chars().count() <= MAX_RESULT_PATH
        && !path.chars().any(char::is_control)
        && !is_git_meta(path)
}

fn clean_top_path(path: &str) -> String {
    line(path, MAX_PATH)
}

fn sanitize_chip(chip: &mut Chip) {
    chip.kind = line(&chip.kind, 16);
    chip.title = line(&chip.title, 160);
    chip.state = chip.state.as_deref().map(|s| line(s, 32));
    let url = line(&chip.url, 512);
    chip.url = clean_http_url(&url).unwrap_or_default();
}

fn sanitize_chips(chips: &mut Vec<Chip>) {
    chips.truncate(MAX_CHIPS);
    for chip in chips.iter_mut() {
        sanitize_chip(chip);
    }
    chips.retain(|chip| !chip.url.is_empty());
}

fn sanitize_changes(changes: &mut Vec<Change>, truncated: &mut bool) {
    if changes.len() > MAX_FILES {
        changes.truncate(MAX_FILES);
        *truncated = true;
    }
    for change in changes.iter_mut() {
        change.status = line(&change.status, 8);
    }
    let before = changes.len();
    changes.retain(|change| valid_result_path(&change.path));
    *truncated |= changes.len() < before;
}

fn sanitize_summary(summary: &mut terminator_relay_proto::review::Summary) {
    summary.project = line(&summary.project, 128);
    summary.name = line(&summary.name, 160);
    summary.branch = line(&summary.branch, 120);
    summary.head = summary.head.as_deref().map(|s| line(s, 64));
    summary.base = summary.base.as_deref().map(|s| line(s, 64));
    sanitize_chips(&mut summary.chips);
}

fn sanitize_tree(
    path: &mut String,
    entries: &mut Vec<terminator_relay_proto::review::TreeEntry>,
    truncated: &mut bool,
) {
    *path = clean_top_path(path);
    if entries.len() > MAX_FILES {
        entries.truncate(MAX_FILES);
        *truncated = true;
    }
    let before = entries.len();
    entries.retain(|entry| valid_result_path(&entry.path) && !entry.name.is_empty());
    *truncated |= entries.len() < before;
}

fn sanitize_search(query: &mut String, paths: &mut Vec<String>, truncated: &mut bool) {
    *query = line(query, 200);
    if paths.len() > MAX_SEARCH {
        paths.truncate(MAX_SEARCH);
        *truncated = true;
    }
    let before = paths.len();
    paths.retain(|path| valid_result_path(path));
    *truncated |= paths.len() < before;
}

fn sanitize_preview(preview: &mut terminator_relay_proto::review::Preview) {
    preview.path = clean_top_path(&preview.path);
    preview.media_type = preview.media_type.as_deref().map(|s| line(s, 64));
    preview.rev = preview
        .rev
        .take()
        .filter(|rev| terminator_relay_proto::review::is_full_hash(rev));
    let before = preview.text.len();
    preview.text = block(&preview.text, MAX_TEXT);
    preview.truncated |= preview.text.len() < before;
    if preview.base64.as_ref().is_some_and(|s| s.len() > 64 * 1024) {
        preview.base64 = None;
        preview.truncated = true;
    }
}

fn sanitize_history(
    path: &mut String,
    commits: &mut Vec<terminator_relay_proto::review::HistoryEntry>,
    truncated: &mut bool,
) {
    *path = clean_top_path(path);
    if commits.len() > MAX_HISTORY {
        commits.truncate(MAX_HISTORY);
        *truncated = true;
    }
    for commit in commits.iter_mut() {
        let before = commit.subject.len();
        commit.hash = line(&commit.hash, 64);
        commit.short = line(&commit.short, 12);
        commit.author = line(&commit.author, 80);
        commit.date = line(&commit.date, 32);
        commit.subject = line(&commit.subject, 200);
        *truncated |= commit.subject.len() < before;
    }
}

fn sanitize_blame(
    path: &mut String,
    lines: &mut Vec<terminator_relay_proto::review::BlameLine>,
    truncated: &mut bool,
) {
    *path = clean_top_path(path);
    if lines.len() > MAX_BLAME_LINES {
        lines.truncate(MAX_BLAME_LINES);
        *truncated = true;
    }
    for entry in lines.iter_mut() {
        let before = entry.text.len();
        entry.hash = line(&entry.hash, 64);
        entry.short = line(&entry.short, 12);
        entry.author = line(&entry.author, 60);
        entry.date = line(&entry.date, 16);
        entry.summary = line(&entry.summary, 120);
        entry.text = line(&entry.text, MAX_LINE);
        *truncated |= entry.text.len() < before;
    }
}

fn sanitize_commit(commit: &mut terminator_relay_proto::review::CommitDetail) {
    commit.hash = line(&commit.hash, 64);
    commit.short = line(&commit.short, 12);
    commit.author = line(&commit.author, 80);
    commit.email = line(&commit.email, 120);
    commit.date = line(&commit.date, 32);
    commit.subject = line(&commit.subject, 200);
    commit.message = block(&commit.message, 4096);
    let before = commit.unified.len();
    commit.unified = block(&commit.unified, MAX_TEXT);
    commit.truncated |= commit.unified.len() < before;
    if commit.files.len() > MAX_COMMIT_FILES {
        commit.files.truncate(MAX_COMMIT_FILES);
        commit.truncated = true;
    }
    sanitize_changes(&mut commit.files, &mut commit.truncated);
    let before = commit.chips.len();
    sanitize_chips(&mut commit.chips);
    commit.truncated |= commit.chips.len() < before;
}

pub(super) fn sanitize(payload: &mut Payload) {
    match payload {
        Payload::Summary { summary } => sanitize_summary(summary),
        Payload::Changes {
            changes, truncated, ..
        } => sanitize_changes(changes, truncated),
        Payload::Diff {
            path,
            unified,
            truncated,
            ..
        } => {
            *path = clean_top_path(path);
            let before = unified.len();
            *unified = block(unified, MAX_TEXT);
            *truncated |= unified.len() < before;
        }
        Payload::Tree {
            path,
            entries,
            truncated,
        } => sanitize_tree(path, entries, truncated),
        Payload::Search {
            query,
            paths,
            truncated,
        } => sanitize_search(query, paths, truncated),
        Payload::Preview { preview } => sanitize_preview(preview),
        Payload::History {
            path,
            commits,
            truncated,
        } => sanitize_history(path, commits, truncated),
        Payload::Blame {
            path,
            lines,
            truncated,
        } => sanitize_blame(path, lines, truncated),
        Payload::Commit { commit } => sanitize_commit(commit),
    }
}
