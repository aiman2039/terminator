//! Known PR/MR and issue chips from the `origin` remote and commit text.
//! Read-only: a CLI lookup runs only when the phone asks for a summary and
//! never prompts; any failure just leaves the chips out.
use super::run::{Repo, git_optional};
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use terminator_core::{CommandOptions, run_command};
use terminator_relay_proto::review::Chip;

const CLI_CAP: Duration = Duration::from_secs(4);
const MAX_CHIPS: usize = 5;

struct Remote {
    base: String,
    /// `gitlab` or `github`.
    kind: &'static str,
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
        (host.to_owned(), path.to_owned())
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let rest = rest.split_once('@').map_or(rest, |(_, rest)| rest);
        let (host, path) = rest.split_once('/')?;
        (host.split(':').next()?.to_owned(), path.to_owned())
    } else if let Some((left, path)) = trimmed.split_once(':') {
        let host = left.rsplit_once('@').map_or(left, |(_, host)| host);
        (host.to_owned(), path.to_owned())
    } else {
        return None;
    };
    let path = path.trim_matches('/');
    if host.is_empty()
        || !path.contains('/')
        || path.split('/').any(|part| part.is_empty() || part == "..")
    {
        return None;
    }
    let kind = if host.to_ascii_lowercase().contains("gitlab") {
        "gitlab"
    } else {
        "github"
    };
    Some(Remote {
        base: format!("https://{host}/{path}"),
        kind,
    })
}

fn origin(repo: &Repo) -> Option<Remote> {
    let text = git_optional(&repo.root, &["remote", "get-url", "origin"], 4096);
    parse_remote(&text)
}

fn cli(root: &Path, program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let path = terminator_core::find_executable(program)?;
    let mut command = Command::new(path);
    command
        .current_dir(root)
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GLAB_NO_PROMPT", "1")
        .env("NO_COLOR", "1");
    let output = run_command(
        command,
        CommandOptions {
            timeout: CLI_CAP,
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
        let bytes = cli(&repo.root, "glab", &["mr", "view", "--output", "json"])?;
        serde_json::from_slice(&bytes).ok()?
    } else {
        let bytes = cli(
            &repo.root,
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
    let url = text(url_key)?;
    if !(url.starts_with("https://") || url.starts_with("http://")) {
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
    let subjects = git_optional(&repo.root, &["log", "-20", "--format=%s", "--"], 64 * 1024);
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
    use super::parse_remote;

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
        let c = parse_remote("ssh://git@host.example/team/app").unwrap();
        assert_eq!(c.base, "https://host.example/team/app");
        assert!(parse_remote("").is_none());
        assert!(parse_remote("https://x/../evil").is_none());
    }
}
