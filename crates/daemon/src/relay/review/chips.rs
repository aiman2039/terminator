//! Known PR/MR and issue chips from the `origin` remote and commit text.
//! Read-only: a CLI lookup runs only when the phone asks for a summary and
//! never prompts; any failure just leaves the chips out.
use super::run::{Repo, remaining};
use std::process::Command;
use std::time::Duration;
use terminator_core::{CommandOptions, run_command};
use terminator_relay_proto::review::{Chip, MAX_CHIPS};

const CLI_CAP: Duration = Duration::from_secs(4);

struct Remote {
    base: String,
    host: String,
    /// `gitlab` or `github`.
    kind: &'static str,
}

/// A host and path with no userinfo or credentials.
fn clean_host_path(host: &str, path: &str) -> Option<(String, String)> {
    let host = host.trim();
    if host.is_empty()
        || host.contains('@')
        || host.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let path = path.trim_matches('/');
    if !path.contains('/') || path.split('/').any(|part| part.is_empty() || part == "..") {
        return None;
    }
    Some((host.to_owned(), path.to_owned()))
}

fn parse_remote(remote: &str) -> Option<Remote> {
    let trimmed = remote.trim().trim_end_matches(".git");
    if trimmed.is_empty() {
        return None;
    }
    let (host, path) = if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    {
        let (host, path) = rest.split_once('/')?;
        clean_host_path(host, path)?
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, rest)| rest);
        let (host, path) = rest.split_once('/')?;
        let host = host.split(':').next()?;
        clean_host_path(host, path)?
    } else if let Some((left, path)) = trimmed.split_once(':') {
        let host = left.rsplit_once('@').map_or(left, |(_, host)| host);
        clean_host_path(host, path)?
    } else {
        return None;
    };
    let lower = host.to_ascii_lowercase();
    let kind = match lower.as_str() {
        "github.com" => "github",
        "gitlab.com" => "gitlab",
        _ => return None,
    };
    Some(Remote {
        base: format!("https://{host}/{path}"),
        host: lower,
        kind,
    })
}

/// An https URL with no credentials; rejects plain http and userinfo.
pub(super) fn clean_http_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    if rest
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(url.to_owned())
}

fn origin(repo: &Repo) -> Option<Remote> {
    let text = repo.git_optional(&["remote", "get-url", "origin"], 4096);
    parse_remote(&text)
}

fn cli(repo: &Repo, program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let path = terminator_core::find_executable(program)?;
    let timeout = remaining(repo.deadline_ms).ok()?.min(CLI_CAP);
    let mut command = Command::new(path);
    command
        .current_dir(&repo.root)
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GLAB_NO_PROMPT", "1")
        .env("NO_COLOR", "1");
    let output = run_command(
        command,
        CommandOptions {
            timeout,
            stdout_limit: 128 * 1024,
            stderr_limit: 4 * 1024,
            ..CommandOptions::default()
        },
    )
    .ok()?;
    Some(output.stdout)
}

fn current_pr(repo: &Repo, remote: &Remote) -> Option<Chip> {
    let value: serde_json::Value = if remote.kind == "gitlab" {
        let bytes = cli(repo, "glab", &["mr", "view", "--output", "json"])?;
        serde_json::from_slice(&bytes).ok()?
    } else {
        let bytes = cli(
            repo,
            "gh",
            &["pr", "view", "--json", "number,title,url,state"],
        )?;
        serde_json::from_slice(&bytes).ok()?
    };
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let (number_key, url_key, title_key, state_key) = if remote.kind == "gitlab" {
        ("iid", "web_url", "title", "state")
    } else {
        ("number", "url", "title", "state")
    };
    let url = clean_http_url(&text(url_key)?)?;
    let expected = format!("https://{}/", remote.host);
    if !url.to_ascii_lowercase().starts_with(&expected) {
        return None;
    }
    Some(Chip {
        kind: if remote.kind == "gitlab" { "mr" } else { "pr" }.into(),
        number: value.get(number_key).and_then(serde_json::Value::as_u64),
        title: text(title_key)
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect(),
        url,
        state: text(state_key).map(|state| state.chars().take(32).collect()),
    })
}

/// Issue references (`#123`) in commit text, bounded and deduped.
fn issue_chips(remote: &Remote, text: &str) -> Vec<Chip> {
    let mut chips: Vec<Chip> = Vec::new();
    for (index, _) in text.match_indices('#') {
        let digits = text
            .get(index.saturating_add(1)..)
            .unwrap_or_default()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>();
        if digits.is_empty() || digits.len() > 10 {
            continue;
        }
        let Ok(number) = digits.parse::<u64>() else {
            continue;
        };
        if number == 0 || chips.iter().any(|chip| chip.number == Some(number)) {
            continue;
        }
        let url = if remote.kind == "gitlab" {
            format!("{}/-/issues/{number}", remote.base)
        } else {
            format!("{}/issues/{number}", remote.base)
        };
        chips.push(Chip {
            kind: "issue".into(),
            number: Some(number),
            title: format!("#{number}"),
            url,
            state: None,
        });
        if chips.len() >= MAX_CHIPS {
            break;
        }
    }
    chips
}

/// PR/MR chip of the current branch (only with Settings → Fetch PR
/// metadata) plus issue references in recent commits.
pub(super) fn for_summary(repo: &Repo, pr_metadata: bool) -> Vec<Chip> {
    let Some(remote) = origin(repo) else {
        return Vec::new();
    };
    let mut chips = Vec::new();
    if pr_metadata && let Some(chip) = current_pr(repo, &remote) {
        chips.push(chip);
    }
    let subjects = repo.git_optional(&["log", "-20", "--format=%s", "--"], 64 * 1024);
    if subjects.is_empty() {
        return chips;
    }
    for chip in issue_chips(&remote, &subjects) {
        if !chips.iter().any(|known| known.url == chip.url) {
            chips.push(chip);
        }
        if chips.len() >= MAX_CHIPS {
            break;
        }
    }
    chips
}

/// Issue references in one commit message.
pub(super) fn for_commit(repo: &Repo, message: &str) -> Vec<Chip> {
    let Some(remote) = origin(repo) else {
        return Vec::new();
    };
    issue_chips(&remote, message)
}

#[cfg(test)]
mod tests {
    use super::{clean_http_url, parse_remote};

    #[test]
    fn parses_https_ssh_and_scp_remotes() {
        let a = parse_remote("https://github.com/acme/app.git").unwrap();
        assert_eq!(
            (a.base.as_str(), a.kind),
            ("https://github.com/acme/app", "github")
        );
        let b = parse_remote("git@gitlab.com:team/app.git").unwrap();
        assert_eq!(
            (b.base.as_str(), b.kind),
            ("https://gitlab.com/team/app", "gitlab")
        );
        assert_eq!(
            parse_remote("https://gitlab.com/acme/app.git")
                .unwrap()
                .kind,
            "gitlab"
        );
        for host in [
            "ssh://git@gitlab.example.com/team/app",
            "ssh://git@host.example/team/app",
            "https://code.example.com/team/app",
            "https://github.example.com/acme/app.git",
            "https://mygithub.com/acme/app.git",
            "https://github.com.evil.example/acme/app.git",
        ] {
            assert!(parse_remote(host).is_none(), "{host}");
        }
        assert!(parse_remote("").is_none());
        assert!(parse_remote("https://x/../evil").is_none());
    }

    #[test]
    fn rejects_or_strips_userinfo_from_remote_urls() {
        assert!(parse_remote("https://user:secret@github.com/acme/app.git").is_none());
        assert!(parse_remote("http://token@github.com/acme/app").is_none());
        let scp = parse_remote("git@github.com:acme/app.git").unwrap();
        assert_eq!(scp.base, "https://github.com/acme/app");
        assert!(!scp.base.contains('@'));
        assert!(clean_http_url("https://u:p@github.com/acme/app/pull/1").is_none());
        assert!(clean_http_url("http://github.com/acme/app/pull/1").is_none());
        assert!(clean_http_url("https://github.com\\@evil.example/pull/1").is_none());
        assert_eq!(
            clean_http_url("https://github.com/acme/app/pull/1").as_deref(),
            Some("https://github.com/acme/app/pull/1")
        );
        assert!(parse_remote("ssh://user:secret@gitlab.com/team/app").is_some());
        assert!(
            !parse_remote("ssh://user:secret@gitlab.com/team/app")
                .unwrap()
                .base
                .contains('@')
        );
    }
}
