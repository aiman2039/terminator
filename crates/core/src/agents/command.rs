//! The agent and the model in an agent command such as
//! `claude --model opus`. The command text stays the only record of the
//! choice: flow files and swarm boards have no separate model field. A
//! command with shell syntax, a subcommand or an unclear model flag is not
//! an [`AgentCommand`]: it is a custom command, and nothing rewrites it.
use std::fmt;

/// Longest model name.
const MAX_MODEL_CHARS: usize = 128;
/// Characters that a shell reads as syntax when they have no quotes.
const SHELL_SYNTAX: &[char] = &[
    ';', '&', '|', '<', '>', '$', '`', '(', ')', '{', '}', '[', ']', '*', '?', '!', '#', '~', '\n',
    '\r',
];

/// Why a model cannot go into a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelError {
    Empty,
    TooLong,
    Control,
    Start,
    Placeholder,
    /// The command is not a plain agent command.
    Custom,
    /// OpenCode names a model together with its provider.
    Provider,
    /// The agent has no known model flag.
    NoFlag(&'static str),
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Type a model name."),
            Self::TooLong => write!(f, "A model name has at most {MAX_MODEL_CHARS} characters."),
            Self::Control => f.write_str("A model name cannot have control characters."),
            Self::Start => f.write_str("A model name cannot start with - or =."),
            Self::Placeholder => {
                f.write_str("A model name cannot have {{…}}. Use a custom command.")
            }
            Self::Custom => {
                f.write_str("A model needs a plain agent command, for example claude or codex.")
            }
            Self::Provider => {
                f.write_str("OpenCode needs provider/model. `opencode models` lists the names.")
            }
            Self::NoFlag(kind) => write!(
                f,
                "{} has no known model flag. Set the model in its own settings.",
                super::display_name(kind)
            ),
        }
    }
}

impl std::error::Error for ModelError {}

/// The spellings of the model flag of agent `kind`, from the CLI's own
/// help. Empty: not known, so no model choice shows.
fn model_flags(kind: &str) -> &'static [&'static str] {
    match kind {
        "claude" | "cursor" => &["--model"],
        // OpenCode: only its `mini` screen has the flag, see [`MINI`].
        "codex" | "opencode" => &["--model", "-m"],
        _ => &[],
    }
}

/// The interactive OpenCode screen that takes `--model`. The full screen
/// (`opencode`) refuses the flag and has no other way to set a model.
const MINI: &str = "mini";
/// A flag of the full OpenCode screen that `mini` refuses.
const FULL_SCREEN_ONLY: &str = "--auto";

/// Whether agent `kind` has a known model flag.
#[must_use]
pub fn takes_model(kind: &str) -> bool {
    !model_flags(kind).is_empty()
}

/// Model aliases that the CLI's own help names.
#[must_use]
pub fn model_aliases(kind: &str) -> &'static [&'static str] {
    match kind {
        "claude" => &["fable", "opus", "sonnet"],
        _ => &[],
    }
}

/// `model` without outer spaces, when it can go into a command.
///
/// # Errors
/// An empty or long name, control characters, a placeholder, or a start
/// that the CLI or the shell would not read as a name.
pub fn check_model(model: &str) -> Result<&str, ModelError> {
    let model = model.trim();
    if model.is_empty() {
        Err(ModelError::Empty)
    } else if model.chars().count() > MAX_MODEL_CHARS {
        Err(ModelError::TooLong)
    } else if model.chars().any(char::is_control) {
        Err(ModelError::Control)
    } else if model.starts_with(['-', '=']) {
        Err(ModelError::Start)
    } else if model.contains("{{") {
        Err(ModelError::Placeholder)
    } else {
        Ok(model)
    }
}

/// [`check_model`] and the form that agent `kind` needs.
///
/// # Errors
/// As [`check_model`], and an OpenCode model without its provider.
pub fn check_agent_model<'a>(kind: &str, model: &'a str) -> Result<&'a str, ModelError> {
    let model = check_model(model)?;
    let full = model
        .split_once('/')
        .is_some_and(|(provider, name)| !provider.is_empty() && !name.is_empty());
    if kind == "opencode" && !full {
        return Err(ModelError::Provider);
    }
    Ok(model)
}

/// A plain agent command: the program and flags, with no shell syntax.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCommand {
    pub kind: &'static str,
    pub model: Option<String>,
    /// OpenCode only: the command starts its `mini` screen.
    mini: bool,
    /// The words without the model flag and `mini`.
    words: Vec<String>,
    /// Where the model flag goes in `words`.
    at: usize,
}

impl AgentCommand {
    /// `None` for a custom command: another program, shell syntax, a
    /// subcommand or prompt as the first argument, or a model flag that is
    /// repeated or has no usable value.
    #[must_use]
    pub fn parse(command: &str) -> Option<Self> {
        let command = command.trim();
        let mut words = shell_words::split(command).ok()?;
        // Quoted syntax is plain text; only the exact quoted form is sure.
        if command.contains(SHELL_SYNTAX) && shell_words::join(&words) != command {
            return None;
        }
        let kind = crate::flow::job::agent_kind(command)?;
        let mini = kind == "opencode" && words.get(1).is_some_and(|word| word == MINI);
        if mini {
            words.remove(1);
        }
        if kind == "opencode" && words.iter().any(|word| word == FULL_SCREEN_ONLY) {
            return None;
        }
        if words.get(1).is_some_and(|word| !word.starts_with('-')) {
            return None;
        }
        let flags = model_flags(kind);
        let end = words
            .iter()
            .position(|word| word == "--")
            .unwrap_or(words.len());
        let is_flag = |word: &&String| {
            flags.iter().any(|flag| {
                word.strip_prefix(flag).is_some_and(|rest| {
                    // `-mNAME` is also the short flag with its value.
                    rest.is_empty() || rest.starts_with('=') || !flag.starts_with("--")
                })
            })
        };
        let head = words.get(..end)?;
        let count = head.iter().filter(is_flag).count();
        let Some(at) = head.iter().position(|word| is_flag(&word)) else {
            return Some(Self {
                kind,
                model: None,
                mini,
                words,
                at: 1,
            });
        };
        if count > 1 {
            return None;
        }
        let flag = words.remove(at);
        let value = match flag.strip_prefix("--model=") {
            Some(value) => value.to_owned(),
            None if flags.contains(&flag.as_str()) && at.saturating_add(1) < end => {
                words.remove(at)
            }
            None => return None,
        };
        (check_model(&value) == Ok(value.as_str())).then_some(Self {
            kind,
            model: Some(value),
            mini,
            words,
            at,
        })
    }

    /// The command with `model`, or with no model flag (`None`: the agent
    /// uses its own settings). Every value is one quoted shell word.
    ///
    /// # Errors
    /// A name that [`check_model`] refuses, or an agent with no known flag.
    pub fn with_model(&self, model: Option<&str>) -> Result<String, ModelError> {
        let mut words = self.words.clone();
        if let Some(model) = model {
            let model = check_agent_model(self.kind, model)?;
            let flag = model_flags(self.kind)
                .first()
                .ok_or(ModelError::NoFlag(self.kind))?;
            words.splice(self.at..self.at, [(*flag).to_owned(), model.to_owned()]);
        }
        // `mini` came with the model, so it goes away with it.
        let takes_mini = model.is_some() || (self.mini && self.model.is_none());
        if self.kind == "opencode" && takes_mini {
            words.insert(1, MINI.to_owned());
        }
        Ok(shell_words::join(words))
    }
}

/// `command` with `model` in place of its own model.
///
/// # Errors
/// A custom command, an agent with no known flag, or a refused name.
pub fn with_model(command: &str, model: &str) -> Result<String, ModelError> {
    AgentCommand::parse(command)
        .ok_or(ModelError::Custom)?
        .with_model(Some(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model, "default" for none, "custom" for a custom command.
    fn model_of(command: &str) -> String {
        AgentCommand::parse(command).map_or("custom".into(), |agent| {
            agent.model.unwrap_or("default".into())
        })
    }

    #[test]
    fn the_model_is_read_and_replaced_in_place() {
        let command = "/opt/bin/claude --permission-mode plan --model opus --verbose";
        let agent = AgentCommand::parse(command).unwrap();
        assert_eq!(
            (agent.kind, agent.model.as_deref()),
            ("claude", Some("opus"))
        );
        assert_eq!(agent.with_model(Some("opus")).unwrap(), command);
        assert_eq!(
            agent.with_model(Some(" sonnet ")).unwrap(),
            "/opt/bin/claude --permission-mode plan --model sonnet --verbose"
        );
        assert_eq!(
            agent.with_model(None).unwrap(),
            "/opt/bin/claude --permission-mode plan --verbose"
        );
        for command in ["codex -m x", "codex --model=x", "codex --model x"] {
            assert_eq!(model_of(command), "x", "{command}");
        }
        assert_eq!(with_model("codex -m x", "y").unwrap(), "codex --model y");
        assert_eq!(with_model("claude", "opus").unwrap(), "claude --model opus");
        assert_eq!(model_of("claude -p -- --model x"), "default");
    }

    #[test]
    fn unclear_commands_stay_custom() {
        for command in [
            "",
            "cargo test",
            "cd app && claude",
            "claude && cargo test",
            "claude --model $MODEL",
            "claude --model {{inputs.model}}",
            "{{agent}}",
            "~/bin/claude",
            "claude --model",
            "claude --model --verbose",
            "claude --model a --model=b",
            "claude 'fix it'",
            "codex exec",
            "codex -mx",
            "claude 'open",
        ] {
            assert_eq!(model_of(command), "custom", "{command}");
        }
    }

    #[test]
    fn model_values_are_one_quoted_word() {
        for model in ["claude-x[1m]", "a b", "it's", "$(touch x)", "a;b", "é"] {
            let command = with_model("claude", model).unwrap();
            assert_eq!(
                shell_words::split(&command).unwrap(),
                ["claude", "--model", model]
            );
            assert_eq!(model_of(&command), model, "{command}");
        }
        for (model, error) in [
            (" ", ModelError::Empty),
            ("-p", ModelError::Start),
            ("=ls", ModelError::Start),
            ("a\nb", ModelError::Control),
            ("a\u{1b}b", ModelError::Control),
            ("{{agent}}", ModelError::Placeholder),
        ] {
            assert_eq!(with_model("claude", model), Err(error), "{model:?}");
        }
        assert_eq!(
            with_model("claude", &"a".repeat(129)),
            Err(ModelError::TooLong)
        );
    }

    #[test]
    fn an_agent_without_a_known_flag_takes_no_model() {
        assert_eq!(model_of("gemini --model x"), "default");
        assert_eq!(with_model("gemini", "x"), Err(ModelError::NoFlag("gemini")));
        assert_eq!(with_model("make", "x"), Err(ModelError::Custom));
        assert!(takes_model("cursor") && !takes_model("gemini"));
    }

    #[test]
    fn an_opencode_model_uses_the_screen_that_takes_the_flag() {
        let command = with_model("opencode --agent build", "openai/gpt-x#high").unwrap();
        assert_eq!(
            command,
            "opencode mini --model 'openai/gpt-x#high' --agent build"
        );
        let agent = AgentCommand::parse(&command).unwrap();
        assert_eq!(agent.model.as_deref(), Some("openai/gpt-x#high"));
        assert_eq!(agent.with_model(None).unwrap(), "opencode --agent build");
        // The user's own `mini` stays without a model.
        let mini = AgentCommand::parse("opencode mini").unwrap();
        assert_eq!(mini.with_model(None).unwrap(), "opencode mini");
        for name in ["gpt-x", "/x", "openai/"] {
            assert_eq!(
                with_model("opencode", name),
                Err(ModelError::Provider),
                "{name}"
            );
        }
        for command in ["opencode run x", "opencode --auto", "opencode mini x"] {
            assert_eq!(model_of(command), "custom", "{command}");
        }
    }

    #[test]
    fn a_model_keeps_the_background_and_prompt_forms() {
        use crate::flow::job::{headless_claude, prompt_command};
        let claude = with_model("claude", "a b").unwrap();
        assert_eq!(
            headless_claude(&claude, true).unwrap(),
            "claude --model 'a b' -p --output-format json"
        );
        let codex = with_model("codex", "x").unwrap();
        assert_eq!(headless_claude(&codex, true), None);
        assert_eq!(
            prompt_command(&codex, std::path::Path::new("/p")),
            r#"codex --model x "$(cat '/p')""#
        );
    }
}
