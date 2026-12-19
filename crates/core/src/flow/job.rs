//! A flow step that runs as a background process of the flow runner, with
//! no terminal: Claude Code without its interactive screen (`claude -p`).
//! The numbers here come only from the JSON result that the agent CLI
//! prints itself (`--output-format json`), never from terminal text.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Run Claude in print mode for a separate prompt or an explicit print
/// flag. Inspect shell words without changing the user's quoting.
pub fn headless_claude(command: &str, has_prompt: bool) -> Option<String> {
    let command = command.trim();
    let words = shell_words::split(command).ok()?;
    if Path::new(words.first()?).file_name()? != "claude" {
        return None;
    }
    let flags = words
        .iter()
        .skip(1)
        .map(String::as_str)
        .take_while(|s| *s != "--");
    let printed = flags.clone().any(|s| matches!(s, "-p" | "--print"));
    if !printed && !has_prompt {
        return None;
    }
    let mut line = command.to_owned();
    if !printed {
        line.push_str(" -p");
    }
    if !flags
        .clone()
        .any(|s| s == "--output-format" || s.starts_with("--output-format="))
    {
        line.push_str(" --output-format json");
    }
    Some(line)
}

/// Shell line that runs `command` with the prompt in `file`.
/// OpenCode's positional argument is a directory; Copilot's is not
/// interactive. The other supported CLIs take the prompt as the last
/// positional argument.
pub fn prompt_command(command: &str, file: &Path) -> String {
    let file = crate::quote(&file.to_string_lossy());
    let prompt = format!("\"$(cat {file})\"");
    match agent_kind(command) {
        Some("opencode") => format!("{command} --prompt {prompt}"),
        Some("copilot") => format!("{command} -i {prompt}"),
        _ => format!("{command} {prompt}"),
    }
}

/// Display only. Never store the command, its arguments or the prompt.
pub fn agent_program(command: &str) -> Option<(&'static str, String)> {
    let words = shell_words::split(command).ok()?;
    let program = Path::new(words.first()?).file_name()?.to_str()?;
    Some((
        crate::agents::match_agent(program, &[])?,
        words.into_iter().next()?,
    ))
}

pub fn agent_kind(command: &str) -> Option<&'static str> {
    agent_program(command).map(|(kind, _)| kind)
}

/// Folder of the job files in a run folder: for each job its prompt
/// result (`KEY.md`), the agent's JSON result (`KEY.json`) and its error
/// output (`KEY.err`).
pub const JOBS: &str = "jobs";
/// The environment variable that tells a job's own `flow` commands which
/// step they belong to: `RUN/STEP/RACER` (racer 0: the step has no race).
pub const JOB_ENV: &str = "TERMINATOR_FLOW_JOB";

/// The background process of one step or racer, and what its agent said
/// about its own session when it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub pid: u32,
    /// The file with the agent's answer text, after the process ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<PathBuf>,
    /// The agent's own conversation ID (`claude --resume ID` opens it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<String>,
    /// Input tokens of the whole conversation, cached tokens included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    /// The cost in millionths of a US dollar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micros: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u64>,
}

/// What the agent's JSON result says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobResult {
    pub is_error: bool,
    /// The agent's answer text.
    pub text: String,
}

#[derive(Deserialize)]
struct ClaudeResult {
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    total_cost_usd: Option<f64>,
    #[serde(default)]
    num_turns: Option<u64>,
    #[serde(default)]
    usage: Option<ClaudeUsage>,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

impl Job {
    /// The file of job `key` with extension `ext` in run folder `dir`.
    #[must_use]
    pub fn file(dir: &Path, key: &str, ext: &str) -> PathBuf {
        dir.join(JOBS).join(format!("{key}.{ext}"))
    }

    /// Takes the session ID, tokens and cost from the JSON result that
    /// Claude Code printed. `None` when `json` is not such a result (for
    /// example the process ended before it printed one).
    pub fn take_result(&mut self, json: &str) -> Option<JobResult> {
        let parsed: ClaudeResult = serde_json::from_str(json.trim()).ok()?;
        self.agent_session = parsed.session_id.filter(|id| plain_id(id));
        if let Some(usage) = parsed.usage {
            let input = usage
                .input_tokens
                .saturating_add(usage.cache_creation_input_tokens)
                .saturating_add(usage.cache_read_input_tokens);
            self.input_tokens = Some(input);
            self.output_tokens = Some(usage.output_tokens);
        }
        self.cost_micros = parsed.total_cost_usd.and_then(micros);
        self.turns = parsed.num_turns;
        Some(JobResult {
            is_error: parsed.is_error,
            text: parsed.result.unwrap_or_default(),
        })
    }

    /// One line for the views: `12.3k in · 2.1k out · $0.42`. Empty when
    /// the agent reported nothing.
    #[must_use]
    pub fn usage_text(&self) -> String {
        let mut parts = Vec::new();
        if let Some(tokens) = self.input_tokens {
            parts.push(format!("{} in", short_count(tokens)));
        }
        if let Some(tokens) = self.output_tokens {
            parts.push(format!("{} out", short_count(tokens)));
        }
        if let Some(cost) = self.cost_micros {
            let cents = cost.saturating_add(5_000) / 10_000;
            parts.push(format!("${}.{:02}", cents / 100, cents % 100));
        }
        parts.join(" · ")
    }
}

/// An ID that is safe to show and to give to the agent CLI as one word.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The value is checked to be finite, not negative and small."
)]
fn micros(usd: f64) -> Option<u64> {
    (usd.is_finite() && (0.0..1.0e9).contains(&usd)).then(|| (usd * 1.0e6).round() as u64)
}

/// `950`, `12.3k`, `1.2M`.
fn short_count(count: u64) -> String {
    match count {
        0..=999 => count.to_string(),
        1_000..=999_999 => format!("{}.{}k", count / 1_000, (count % 1_000) / 100),
        _ => format!("{}.{}M", count / 1_000_000, (count % 1_000_000) / 100_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_takes_session_tokens_and_cost_from_the_agents_json_result() {
        let json = r#"{"type":"result","subtype":"success","is_error":false,
            "result":"The plan is in PLAN.md","session_id":"1938aac1-6812",
            "total_cost_usd":0.4172,"num_turns":7,
            "usage":{"input_tokens":300,"cache_creation_input_tokens":2000,
                     "cache_read_input_tokens":10000,"output_tokens":2150}}"#;
        let mut job = Job::default();
        let result = job.take_result(json).expect("result");
        assert_eq!(
            result,
            JobResult {
                is_error: false,
                text: "The plan is in PLAN.md".into()
            }
        );
        assert_eq!(job.agent_session.as_deref(), Some("1938aac1-6812"));
        assert_eq!(
            (job.input_tokens, job.output_tokens),
            (Some(12_300), Some(2_150))
        );
        assert_eq!((job.cost_micros, job.turns), (Some(417_200), Some(7)));
        assert_eq!(job.usage_text(), "12.3k in · 2.1k out · $0.42");
    }

    #[test]
    fn prompt_command_matches_each_supported_agent_cli() {
        let file = Path::new("/data/plan.txt");
        for command in [
            "claude",
            "codex",
            "muse",
            "grok",
            "cursor-agent",
            "gemini",
            "droid",
            "qwen",
            "/opt/bin/claude --model opus",
        ] {
            assert_eq!(
                prompt_command(command, file),
                format!(r#"{command} "$(cat '/data/plan.txt')""#),
                "{command}"
            );
        }
        assert_eq!(
            prompt_command("opencode --model x", file),
            r#"opencode --model x --prompt "$(cat '/data/plan.txt')""#
        );
        assert_eq!(
            prompt_command("copilot", file),
            r#"copilot -i "$(cat '/data/plan.txt')""#
        );
    }

    #[test]
    fn job_without_a_json_result_has_no_numbers() {
        let mut job = Job::default();
        assert_eq!(job.take_result("Permission allow rule …\nok"), None);
        assert_eq!(job.take_result(""), None);
        assert_eq!(job.usage_text(), "");
        // An ID that is not a plain word is never kept.
        let odd = r#"{"is_error":true,"result":"no","session_id":"a b; rm"}"#;
        assert!(job.take_result(odd).expect("result").is_error);
        assert_eq!(job.agent_session, None);
    }
}
