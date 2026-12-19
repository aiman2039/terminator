//! File history, blame and one commit view.
use super::run::{Repo, is_private_path, resolve_commit, truncate};
use anyhow::{Result, bail};
use terminator_relay_proto::review::{
    BlameLine, CommitDetail, HistoryEntry, MAX_BLAME_LINES, MAX_COMMIT_FILES, MAX_HISTORY,
    MAX_LINE, MAX_TEXT, Payload,
};

/// Commits that touched `path`, newest first, following renames.
pub(super) fn history(repo: &Repo, path: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    if path.is_empty() {
        bail!("Not a file");
    }
    let path = path.as_str();
    if is_private_path(path) || repo.ignored(path)? {
        bail!("Path is not available");
    }
    let git_path = repo.git_path(path);
    let limit = MAX_HISTORY.saturating_add(1).to_string();
    let bytes = repo.git(
        &[
            "log",
            "--follow",
            "--date=short",
            "--format=%H%x1f%h%x1f%an%x1f%ad%x1f%s",
            "-n",
            &limit,
            "--",
            &git_path,
        ],
        1024 * 1024,
    )?;
    let text = String::from_utf8_lossy(&bytes);
    let mut commits = Vec::new();
    let mut truncated = false;
    for line in text.lines() {
        let mut fields = line.split('\u{1f}');
        let Some(hash) = fields.next() else {
            continue;
        };
        let Some(short) = fields.next() else {
            continue;
        };
        let author = fields.next().unwrap_or_default();
        let date = fields.next().unwrap_or_default();
        let subject = fields.next().unwrap_or_default();
        if commits.len() >= MAX_HISTORY {
            truncated = true;
            break;
        }
        commits.push(HistoryEntry {
            hash: hash.chars().take(64).collect(),
            short: short.chars().take(12).collect(),
            author: backslash_clear(author, 80),
            date: date.chars().take(32).collect(),
            subject: backslash_clear(subject, 200),
        });
    }
    Ok(Payload::History {
        path: path.to_owned(),
        commits,
        truncated,
    })
}

/// Blame annotations for the first lines of `path`.
pub(super) fn blame(repo: &Repo, path: &str) -> Result<Payload> {
    let path = repo.relative_path(path)?;
    if path.is_empty() {
        bail!("Not a file");
    }
    let path = path.as_str();
    if is_private_path(path) || repo.ignored(path)? {
        bail!("Path is not available");
    }
    let git_path = repo.git_path(path);
    let range = format!("1,{}", MAX_BLAME_LINES.saturating_add(1));
    let bytes = repo.git(
        &[
            "blame",
            "--no-textconv",
            "--line-porcelain",
            "-L",
            &range,
            "--",
            &git_path,
        ],
        2 * 1024 * 1024,
    )?;
    let text = String::from_utf8_lossy(&bytes);
    let (lines, truncated) = parse_blame(&text);
    Ok(Payload::Blame {
        path: path.to_owned(),
        lines,
        truncated,
    })
}

fn parse_blame(text: &str) -> (Vec<BlameLine>, bool) {
    const BUDGET: usize = 22 * 1024;
    let mut lines = Vec::new();
    let mut budget = 0usize;
    let mut hash = String::new();
    let mut author = String::new();
    let mut time = 0i64;
    let mut summary = String::new();
    let mut line_no = 0u32;
    let mut truncated = false;
    for raw in text.lines() {
        if let Some(rest) = raw.strip_prefix("author ") {
            rest.clone_into(&mut author);
        } else if let Some(rest) = raw.strip_prefix("author-time ") {
            time = rest.parse().unwrap_or(0);
        } else if let Some(rest) = raw.strip_prefix("summary ") {
            rest.clone_into(&mut summary);
        } else if let Some(code) = raw.strip_prefix('\t') {
            if lines.len() >= MAX_BLAME_LINES {
                truncated = true;
                break;
            }
            let uncommitted = !hash.is_empty() && hash.bytes().all(|byte| byte == b'0');
            let (line_text, _) = truncate(code, MAX_LINE);
            let entry = BlameLine {
                line: line_no.max(u32::try_from(lines.len()).unwrap_or(0).saturating_add(1)),
                hash: hash.chars().take(64).collect(),
                short: if uncommitted {
                    "Working tree".into()
                } else {
                    hash.chars().take(8).collect()
                },
                author: backslash_clear(&author, 60),
                date: if uncommitted || time <= 0 {
                    String::new()
                } else {
                    ymd(time)
                },
                summary: backslash_clear(&summary, 120),
                text: line_text,
                uncommitted,
            };
            let cost = entry
                .text
                .len()
                .saturating_add(entry.author.len())
                .saturating_add(entry.summary.len())
                .saturating_add(96);
            if budget.saturating_add(cost) > BUDGET && !lines.is_empty() {
                truncated = true;
                break;
            }
            budget = budget.saturating_add(cost);
            lines.push(entry);
        } else if let Some((first, rest)) = raw.split_once(' ') {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            if first.len() >= 40
                && first.bytes().all(|byte| byte.is_ascii_hexdigit())
                && fields.len() >= 2
            {
                first.clone_into(&mut hash);
                line_no = fields
                    .get(1)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
            }
        }
    }
    (lines, truncated)
}

struct Header {
    full: String,
    short: String,
    author: String,
    email: String,
    date: String,
    subject: String,
    message: String,
}

/// One commit: headers, changed files, unified diff and issue chips.
pub(super) fn commit(repo: &Repo, hash: &str) -> Result<Payload> {
    let resolved = resolve_commit(repo, hash)?;
    let header = commit_header(repo, &resolved)?;
    let (files, files_truncated, paths) = commit_files(repo, &resolved)?;
    let (unified, mut truncated) = commit_diff(repo, &resolved, &paths)?;
    truncated |= files_truncated;
    let message_text = truncate(header.message.trim(), 4096).0;
    let chips = super::chips::for_commit(repo, &message_text);
    Ok(Payload::Commit {
        commit: CommitDetail {
            hash: header.full,
            short: header.short,
            author: header.author,
            email: header.email,
            date: header.date,
            subject: header.subject,
            message: message_text,
            files,
            unified,
            truncated,
            chips,
        },
    })
}

fn commit_header(repo: &Repo, resolved: &str) -> Result<Header> {
    let format = "%H%x1f%h%x1f%an%x1f%ae%x1f%ad%x1f%s%x1f%B";
    let header = repo.git_optional(
        &[
            "show",
            "-s",
            "--date=short",
            &format!("--format={format}"),
            resolved,
            "--",
        ],
        128 * 1024,
    );
    let mut fields = header.splitn(7, '\u{1f}');
    let full = fields.next().unwrap_or(resolved);
    if full.trim().is_empty() {
        bail!("Commit not found");
    }
    Ok(Header {
        full: full.trim().chars().take(64).collect(),
        short: fields.next().unwrap_or_default().chars().take(12).collect(),
        author: backslash_clear(fields.next().unwrap_or_default(), 80),
        email: backslash_clear(fields.next().unwrap_or_default(), 120),
        date: fields.next().unwrap_or_default().chars().take(32).collect(),
        subject: backslash_clear(fields.next().unwrap_or_default(), 200),
        message: fields.next().unwrap_or_default().to_owned(),
    })
}

fn commit_files(
    repo: &Repo,
    resolved: &str,
) -> Result<(
    Vec<terminator_relay_proto::review::Change>,
    bool,
    Vec<String>,
)> {
    let status_bytes = repo.git(
        &[
            "show",
            "--name-status",
            "-z",
            "--format=",
            "--first-parent",
            "-m",
            "--find-renames",
            resolved,
            "--",
        ],
        1024 * 1024,
    )?;
    let mut files = super::status::parse_name_status(repo, &status_bytes);
    let candidates: Vec<String> = files.iter().map(|(path, _)| path.clone()).collect();
    let ignored = repo.ignored_set(&candidates)?;
    files.retain(|(path, _)| !ignored.contains(path));
    let truncated = files.len() > MAX_COMMIT_FILES;
    if truncated {
        files.truncate(MAX_COMMIT_FILES);
    }
    let paths: Vec<String> = files.iter().map(|(path, _)| path.clone()).collect();
    let mut list: Vec<terminator_relay_proto::review::Change> = files
        .into_iter()
        .map(|(path, status)| terminator_relay_proto::review::Change {
            path,
            status,
            added: None,
            deleted: None,
        })
        .collect();
    list.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((list, truncated, paths))
}

fn commit_diff(repo: &Repo, resolved: &str, paths: &[String]) -> Result<(String, bool)> {
    if paths.is_empty() {
        return Ok((String::new(), false));
    }
    let git_paths: Vec<String> = paths.iter().map(|path| repo.git_path(path)).collect();
    let mut args = vec![
        "show",
        "--format=",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        resolved,
        "--",
    ];
    args.extend(git_paths.iter().map(String::as_str));
    let diff_bytes = repo.git(&args, MAX_TEXT * 4)?;
    let binary = super::status::looks_binary(&diff_bytes);
    let raw_diff = String::from_utf8_lossy(&diff_bytes);
    let (mut unified, truncated) = truncate(&raw_diff, MAX_TEXT);
    if truncated {
        unified = super::status::cut_last_line(&unified);
    }
    let unified = if binary {
        String::new()
    } else {
        super::status::limit_lines(&unified)
    };
    Ok((unified, truncated))
}

fn backslash_clear(text: &str, max: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    truncate(&clean, max).0
}

/// `YYYY-MM-DD` from Unix seconds (UTC).
fn ymd(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let z = days.saturating_add(719_468);
    let era = if z >= 0 { z } else { z.saturating_sub(146_096) } / 146_097;
    let doe = z.saturating_sub(era.saturating_mul(146_097));
    let yoe = doe
        .saturating_sub(doe / 1_460)
        .saturating_add(doe / 36_524)
        .saturating_sub(doe / 146_096)
        / 365;
    let year = yoe.saturating_add(era.saturating_mul(400));
    let doy = doe.saturating_sub(
        yoe.saturating_mul(365)
            .saturating_add(yoe / 4)
            .saturating_sub(yoe / 100),
    );
    let mp = doy.saturating_mul(5).saturating_add(2) / 153;
    let day = doy
        .saturating_sub(mp.saturating_mul(153).saturating_add(2) / 5)
        .saturating_add(1);
    let month = if mp < 10 {
        mp.saturating_add(3)
    } else {
        mp.saturating_sub(9)
    };
    let year = if month <= 2 {
        year.saturating_add(1)
    } else {
        year
    };
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::ymd;

    #[test]
    fn formats_unix_time_as_utc_date() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_700_000_000), "2023-11-14");
    }
}
