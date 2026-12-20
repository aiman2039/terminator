//! Fit a sanitized review response under the relay frame limit.
use super::run::truncate;
use super::sanitize;
use terminator_relay_proto::app::{Response, error_code};
use terminator_relay_proto::review::{Change, Payload};
use terminator_relay_proto::session::MAX_PLAINTEXT;

const BUDGET: usize = MAX_PLAINTEXT.saturating_sub(512);

/// Shrinks a vector by about a quarter. False when it has one item or less.
fn reduce<T>(items: &mut Vec<T>) -> bool {
    if items.len() <= 1 {
        return false;
    }
    let keep = items.len().saturating_mul(3).saturating_div(4).max(1);
    items.truncate(keep);
    true
}

fn trim_text(text: &mut String, truncated: &mut bool) -> bool {
    if text.len() <= 16 {
        return false;
    }
    *text = truncate(text, text.len() / 2).0;
    *truncated = true;
    true
}

fn trim_summary(summary: &mut terminator_relay_proto::review::Summary) -> bool {
    if summary.chips.pop().is_some() {
        return true;
    }
    for field in [&mut summary.name, &mut summary.branch] {
        if field.len() > 16 {
            *field = truncate(field, field.len() / 2).0;
            return true;
        }
    }
    false
}

fn trim_changes(changes: &mut Vec<Change>, truncated: &mut bool) -> bool {
    if changes.is_empty() {
        return false;
    }
    if reduce(changes) {
        *truncated = true;
        return true;
    }
    // Never cut a path: drop the last row instead.
    changes.clear();
    *truncated = true;
    true
}

fn trim_commit(commit: &mut terminator_relay_proto::review::CommitDetail) -> bool {
    if trim_text(&mut commit.unified, &mut commit.truncated) {
        return true;
    }
    if commit.message.len() > 32 {
        commit.message = truncate(&commit.message, commit.message.len() / 2).0;
        commit.truncated = true;
        return true;
    }
    if reduce(&mut commit.files) {
        commit.truncated = true;
        return true;
    }
    commit.chips.pop().is_some()
}

/// Shrinks one payload step. False when nothing more can be removed.
fn trim_once(payload: &mut Payload) -> bool {
    match payload {
        Payload::Summary { summary } => trim_summary(summary),
        Payload::Changes {
            changes, truncated, ..
        } => trim_changes(changes, truncated),
        Payload::Diff {
            unified, truncated, ..
        } => trim_text(unified, truncated),
        Payload::Tree {
            entries, truncated, ..
        } => {
            let changed = reduce(entries);
            *truncated |= changed;
            changed
        }
        Payload::Search {
            paths, truncated, ..
        } => {
            if paths.is_empty() {
                return false;
            }
            if reduce(paths) {
                *truncated = true;
                return true;
            }
            paths.clear();
            *truncated = true;
            true
        }
        Payload::Preview { preview } => {
            if preview.base64.take().is_some() {
                preview.truncated = true;
                return true;
            }
            trim_text(&mut preview.text, &mut preview.truncated)
        }
        Payload::History {
            commits, truncated, ..
        } => {
            let changed = reduce(commits);
            *truncated |= changed;
            changed
        }
        Payload::Blame {
            lines, truncated, ..
        } => {
            let changed = reduce(lines);
            *truncated |= changed;
            changed
        }
        Payload::Commit { commit } => trim_commit(commit),
    }
}

/// Sanitizes and fits one review response under the relay frame limit.
pub(super) fn response(id: u64, mut payload: Payload) -> Response {
    sanitize::sanitize(&mut payload);
    loop {
        let candidate = Response::with_review(id, payload.clone());
        match serde_json::to_vec(&candidate) {
            Ok(bytes) if bytes.len() <= BUDGET => return candidate,
            Ok(_) => {
                if !trim_once(&mut payload) {
                    return Response::failed(id, error_code::FAILED, "Review answer is too large.");
                }
            }
            Err(_) => {
                return Response::failed(
                    id,
                    error_code::FAILED,
                    "Review answer could not be encoded.",
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminator_relay_proto::review::{
        BlameLine, Chip, MAX_BLAME_LINES, MAX_RESULT_PATH, MAX_TEXT,
    };

    fn json_len(response: &Response) -> usize {
        serde_json::to_vec(response).unwrap().len()
    }

    #[test]
    fn huge_diff_and_preview_fit_one_frame() {
        let huge = format!("\x1b[31m{}\x1b[0m\r\n", "x".repeat(200_000));
        let payload = Payload::Diff {
            path: "a.rs".into(),
            scope: terminator_relay_proto::review::Scope::Unstaged,
            unified: huge,
            truncated: false,
            binary: false,
            added: 1,
            deleted: 0,
        };
        let response = self::response(1, payload);
        assert!(json_len(&response) <= MAX_PLAINTEXT);
        let Some(Payload::Diff {
            unified, truncated, ..
        }) = response.review.as_deref()
        else {
            panic!("diff");
        };
        assert!(*truncated);
        assert!(!unified.contains('\x1b'));
        assert!(unified.len() <= MAX_TEXT);
        let payload = Payload::Preview {
            preview: terminator_relay_proto::review::Preview {
                path: "big.txt".into(),
                text: "y".repeat(200_000),
                binary: false,
                truncated: false,
                bytes: 200_000,
                base64: None,
                media_type: None,
                rev: None,
            },
        };
        let response = self::response(2, payload);
        assert!(json_len(&response) <= MAX_PLAINTEXT);
        let Some(Payload::Preview { preview }) = response.review.as_deref() else {
            panic!("preview");
        };
        assert!(preview.truncated && preview.text.len() <= MAX_TEXT);
    }

    #[test]
    fn many_rows_and_long_paths_are_bounded_and_sanitized() {
        let changes: Vec<Change> = (0..terminator_relay_proto::review::MAX_FILES)
            .map(|index| Change {
                path: format!("dir{index}/\u{1b}[31m{}\n", "p".repeat(2_000)),
                status: "M \n".into(),
                added: Some(1),
                deleted: None,
            })
            .collect();
        let response = self::response(
            3,
            Payload::Changes {
                scope: terminator_relay_proto::review::Scope::Unstaged,
                changes,
                truncated: false,
            },
        );
        assert!(json_len(&response) <= MAX_PLAINTEXT);
        let Some(Payload::Changes {
            changes, truncated, ..
        }) = response.review.as_deref()
        else {
            panic!("changes");
        };
        assert!(*truncated);
        for change in changes {
            assert!(change.path.len() <= MAX_RESULT_PATH);
            assert!(!change.path.chars().any(char::is_control));
            assert!(!change.status.chars().any(char::is_control));
        }
    }

    #[test]
    fn long_or_control_paths_are_dropped_not_cut() {
        let prefix = "a".repeat(MAX_RESULT_PATH.saturating_add(8));
        let changes = vec![
            Change {
                path: format!("{prefix}x"),
                status: "M ".into(),
                added: None,
                deleted: None,
            },
            Change {
                path: "ok/a.rs".into(),
                status: "M ".into(),
                added: Some(1),
                deleted: None,
            },
            Change {
                path: "bad\npath.rs".into(),
                status: "M ".into(),
                added: None,
                deleted: None,
            },
        ];
        let response = self::response(
            6,
            Payload::Changes {
                scope: terminator_relay_proto::review::Scope::Unstaged,
                changes,
                truncated: false,
            },
        );
        let Some(Payload::Changes {
            changes, truncated, ..
        }) = response.review.as_deref()
        else {
            panic!("changes");
        };
        assert!(*truncated);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "ok/a.rs");
    }

    #[test]
    fn blame_and_chip_urls_are_sanitized() {
        let lines: Vec<BlameLine> = (0..MAX_BLAME_LINES)
            .map(|index| BlameLine {
                line: u32::try_from(index).unwrap_or(0).saturating_add(1),
                hash: "abc".into(),
                short: "abc".into(),
                author: "A\nB".into(),
                date: "2026-01-01".into(),
                summary: "s\x1b".into(),
                text: format!("line\x07{}", "z".repeat(2_000)),
                uncommitted: false,
            })
            .collect();
        let response = self::response(
            4,
            Payload::Blame {
                path: "a.rs".into(),
                lines,
                truncated: false,
            },
        );
        assert!(json_len(&response) <= MAX_PLAINTEXT);
        let Some(Payload::Blame { lines, .. }) = response.review.as_deref() else {
            panic!("blame");
        };
        for line in lines {
            assert!(!line.text.chars().any(char::is_control));
            assert!(!line.author.chars().any(char::is_control));
            assert!(!line.summary.chars().any(char::is_control));
        }
        let summary = terminator_relay_proto::review::Summary {
            project: "p".into(),
            name: "n".into(),
            remote: false,
            branch: "main".into(),
            head: None,
            base: None,
            unstaged: 0,
            staged: 0,
            branch_changes: 0,
            chips: vec![
                Chip {
                    kind: "pr".into(),
                    number: Some(1),
                    title: "t\n".into(),
                    url: "https://user:secret@github.com/a/b/pull/1".into(),
                    state: None,
                },
                Chip {
                    kind: "issue".into(),
                    number: Some(2),
                    title: "ok".into(),
                    url: "https://github.com/a/b/issues/2".into(),
                    state: Some("open\n".into()),
                },
            ],
        };
        let response = self::response(5, Payload::Summary { summary });
        let Some(Payload::Summary { summary }) = response.review.as_deref() else {
            panic!("summary");
        };
        assert_eq!(summary.chips.len(), 1);
        assert_eq!(summary.chips[0].url, "https://github.com/a/b/issues/2");
        assert!(
            !summary.chips[0]
                .state
                .as_deref()
                .unwrap_or("")
                .contains('\n')
        );
    }
}
