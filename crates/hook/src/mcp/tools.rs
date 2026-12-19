//! MCP tools: each one is a `terminator-hook ctl` command line. The tool
//! arguments become that command line, and `ctl` parses and runs it, so a
//! tool has exactly the ctl limits: no agent launch, Enter only when
//! `enter` is true, and every worktree removal refusal of the daemon.
//! The `flow_*` tools are `terminator-hook flow` command lines for a
//! step's own agent; no tool runs, approves, rejects or cancels a flow.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};

/// One tool argument.
pub(super) struct Arg {
    pub(super) name: &'static str,
    pub(super) kind: Kind,
    pub(super) required: bool,
    pub(super) about: &'static str,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    /// A positional value after `--`.
    Positional,
    /// `--flag=VALUE`.
    Option(&'static str),
    /// `--flag=VALUE` repeated for each string in an array.
    OptionList(&'static str),
    /// `--flag` when true.
    Flag(&'static str),
    /// `--flag=N` for a non-negative integer.
    Integer(&'static str),
    /// A positional value from a fixed list.
    Choice(&'static [&'static str]),
    /// `--flag=VALUE` from a fixed list.
    OptionChoice(&'static str, &'static [&'static str]),
}

pub(super) struct Tool {
    pub(super) name: &'static str,
    /// The ctl words before the arguments.
    pub(super) command: &'static [&'static str],
    pub(super) about: &'static str,
    pub(super) args: &'static [Arg],
}

pub(super) const fn req(name: &'static str, kind: Kind, about: &'static str) -> Arg {
    Arg {
        name,
        kind,
        required: true,
        about,
    }
}

pub(super) const fn opt(name: &'static str, kind: Kind, about: &'static str) -> Arg {
    Arg {
        name,
        kind,
        required: false,
        about,
    }
}

use Kind::{Choice, Flag, Integer, OptionChoice, Positional};

const SESSION: Arg = req("session", Positional, "Session ID");
const PROJECT: Arg = req("project", Positional, "Project ID, path or name");

const TOOLS: &[Tool] = &[
    Tool {
        name: "list",
        command: &["list"],
        about: "Projects, sessions, worktrees, agents and terminal notices.",
        args: &[],
    },
    Tool {
        name: "agents",
        command: &["agents"],
        about: "Agents with their hook-reported state and age in seconds.",
        args: &[opt(
            "project",
            Kind::Option("--project"),
            "Only this project",
        )],
    },
    Tool {
        name: "wait",
        command: &["wait"],
        about: "Wait for a hook-reported agent state. Never reads terminal text.",
        args: &[
            SESSION,
            req(
                "state",
                OptionChoice("--state", &["waiting", "done", "failed", "any-stop"]),
                "State to wait for",
            ),
            opt("timeout", Integer("--timeout"), "Seconds to wait"),
            opt(
                "changed",
                Flag("--changed"),
                "Accept only a newer agent record (use after send with enter)",
            ),
        ],
    },
    Tool {
        name: "read",
        command: &["read"],
        about: "Terminal text of a session: saved history, or the visible screen.",
        args: &[
            SESSION,
            opt("screen", Flag("--screen"), "Read the visible screen"),
        ],
    },
    Tool {
        name: "send",
        command: &["send"],
        about: "Type literal text into a session. Enter is pressed only when `enter` is true.",
        args: &[
            SESSION,
            req(
                "text",
                Positional,
                "Text to type: no line breaks or control characters, at most 1 MiB",
            ),
            opt("enter", Flag("--enter"), "Press Enter after the text"),
        ],
    },
    Tool {
        name: "create",
        command: &["create"],
        about: "Create a shell (or an editor for `file`) in a new tab. Starts no agent.",
        args: &[
            PROJECT,
            opt("cwd", Kind::Option("--cwd"), "Working folder"),
            opt(
                "file",
                Kind::Option("--file"),
                "Open this file in an editor",
            ),
            opt("background", Flag("--background"), "Create without a GUI"),
        ],
    },
    Tool {
        name: "split",
        command: &["split"],
        about: "Create a shell beside a session.",
        args: &[
            SESSION,
            req(
                "direction",
                Choice(&["left", "right", "up", "down"]),
                "Side",
            ),
        ],
    },
    Tool {
        name: "spawn",
        command: &["spawn"],
        about: "Create a child terminal of a live session, optionally in a new worktree. \
                `agent` is typed without Enter; start it with `send` and `enter`.",
        args: &[
            req("parent", Kind::Option("--parent"), "Parent session ID"),
            opt(
                "worktree",
                Kind::Option("--worktree"),
                "Add worktree terminator/NAME first",
            ),
            opt("agent", Kind::Option("--agent"), "One-line command to type"),
            opt("background", Flag("--background"), "Create without a GUI"),
        ],
    },
    Tool {
        name: "focus",
        command: &["focus"],
        about: "Show and focus a session in the GUI.",
        args: &[SESSION],
    },
    Tool {
        name: "open_file",
        command: &["open-file"],
        about: "Open a file in the GUI with its default viewer.",
        args: &[
            PROJECT,
            req("path", Positional, "File path"),
            opt("text", Flag("--text"), "Open as text"),
        ],
    },
    Tool {
        name: "notify",
        command: &["notify"],
        about: "Post a terminal notice for a session.",
        args: &[
            SESSION,
            req("body", Positional, "Notice text"),
            opt("title", Kind::Option("--title"), "Notice title"),
        ],
    },
    Tool {
        name: "worktree_list",
        command: &["worktree", "list"],
        about: "Git worktrees of a project.",
        args: &[PROJECT],
    },
    Tool {
        name: "worktree_add",
        command: &["worktree", "add"],
        about: "Add a Git worktree and register it as a project.",
        args: &[
            PROJECT,
            req("path", Positional, "New checkout folder"),
            opt("branch", Kind::Option("--branch"), "New branch name"),
            opt(
                "start",
                Kind::Option("--start"),
                "Start revision (default HEAD)",
            ),
        ],
    },
    Tool {
        name: "worktree_remove",
        command: &["worktree", "remove"],
        about: "Remove a worktree project. Refused for dirty, locked or live-session checkouts.",
        args: &[req(
            "project",
            Positional,
            "Worktree project ID, path or name",
        )],
    },
    Tool {
        name: "flow_context",
        command: &["flow", "context"],
        about: "For a flow step's agent: its run, its step and the steps it needs.",
        args: &[FLOW_SESSION],
    },
    Tool {
        name: "flow_inbox",
        command: &["flow", "inbox"],
        about: "For a flow step's agent: read messages stored in its mailbox.",
        args: &[FLOW_SESSION],
    },
    Tool {
        name: "flow_report",
        command: &["flow", "report"],
        about: "For a flow step's agent: end its own step as done or failed.",
        args: &[
            req("result", Choice(&["done", "failed"]), "The step's result"),
            opt(
                "note",
                Kind::Option("--note"),
                "Result note or failure reason",
            ),
            opt(
                "outputs",
                Kind::OptionList("--output"),
                "Output file paths produced by this step",
            ),
            FLOW_SESSION,
        ],
    },
    Tool {
        name: "flow_ask",
        command: &["flow", "ask"],
        about: "For a flow step's agent: ask the user a question and wait for the answer.",
        args: &[
            req("question", Positional, "The question"),
            opt(
                "timeout",
                Integer("--timeout"),
                "Seconds to wait (default 1800)",
            ),
            FLOW_SESSION,
        ],
    },
    Tool {
        name: "flow_propose",
        command: &["flow", "propose"],
        about: "For a flow step's agent: propose a new step to run inside this flow.",
        args: &[
            req("id", Positional, "New step ID (a-z, 0-9, - or _)"),
            req(
                "command",
                Positional,
                "Command to run in the new step's terminal",
            ),
            opt(
                "prompt",
                Kind::Option("--prompt"),
                "Optional prompt for the agent",
            ),
            opt(
                "cwd",
                Kind::Option("--cwd"),
                "Optional relative folder inside project",
            ),
            opt(
                "worktree",
                Kind::Option("--worktree"),
                "Optional managed worktree name",
            ),
            opt(
                "needs",
                Kind::OptionList("--needs"),
                "Step IDs this step waits for (defaults to proposing step)",
            ),
            FLOW_SESSION,
        ],
    },
    Tool {
        name: "flow_status",
        command: &["flow", "status"],
        about: "The state of every step of a flow run.",
        args: &[req("run", Positional, "Run name")],
    },
];

const FLOW_SESSION: Arg = opt(
    "session",
    Kind::Option("--session"),
    "The step's terminal session ID (default: this terminal)",
);

fn arg_schema(arg: &Arg) -> Value {
    let mut schema = match arg.kind {
        Kind::Positional | Kind::Option(_) => json!({"type": "string"}),
        Kind::OptionList(_) => json!({"type": "array", "items": {"type": "string"}}),
        Kind::Flag(_) => json!({"type": "boolean"}),
        Kind::Integer(_) => json!({"type": "integer", "minimum": 0}),
        Kind::Choice(values) | Kind::OptionChoice(_, values) => {
            json!({"type": "string", "enum": values})
        }
    };
    super::insert(&mut schema, "description", arg.about.into());
    schema
}

/// The `tools/list` entries, in a fixed order.
pub(super) fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .chain(super::swarm_tools::SWARM_TOOLS.iter())
        .map(|tool| {
            let properties: Map<String, Value> = tool
                .args
                .iter()
                .map(|arg| (arg.name.to_owned(), arg_schema(arg)))
                .collect();
            let required: Vec<&str> = tool
                .args
                .iter()
                .filter(|arg| arg.required)
                .map(|arg| arg.name)
                .collect();
            json!({
                "name": tool.name,
                "description": tool.about,
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": required,
                    "additionalProperties": false,
                },
            })
        })
        .collect()
}

fn text(name: &str, value: &Value) -> Result<String> {
    value
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("`{name}` must be a string"))
}

fn one(arg: &Arg, value: &Value, flags: &mut Vec<String>, values: &mut Vec<String>) -> Result<()> {
    match arg.kind {
        Kind::Positional => values.push(text(arg.name, value)?),
        Kind::Option(flag) => flags.push(format!("{flag}={}", text(arg.name, value)?)),
        Kind::OptionList(flag) => {
            let items = value
                .as_array()
                .with_context(|| format!("`{}` must be an array of strings", arg.name))?;
            for item in items {
                flags.push(format!("{flag}={}", text(arg.name, item)?));
            }
        }
        Kind::Flag(flag) => {
            if value
                .as_bool()
                .with_context(|| format!("`{}` must be true or false", arg.name))?
            {
                flags.push(flag.to_owned());
            }
        }
        Kind::Integer(flag) => {
            let number = value
                .as_u64()
                .with_context(|| format!("`{}` must be a non-negative integer", arg.name))?;
            flags.push(format!("{flag}={number}"));
        }
        Kind::Choice(allowed) | Kind::OptionChoice(_, allowed) => {
            let choice = text(arg.name, value)?;
            ensure!(
                allowed.contains(&choice.as_str()),
                "`{}` must be one of {}",
                arg.name,
                allowed.join(", ")
            );
            match arg.kind {
                Kind::OptionChoice(flag, _) => flags.push(format!("{flag}={choice}")),
                _ => values.push(choice),
            }
        }
    }
    Ok(())
}

/// The ctl command line for a tool call: options as `--flag=value`, then
/// `--`, then the positional values, so no value can become an option.
/// `None` for an unknown tool.
pub(crate) fn argv(name: &str, arguments: &Map<String, Value>) -> Option<Result<Vec<String>>> {
    let tool = TOOLS
        .iter()
        .chain(super::swarm_tools::SWARM_TOOLS.iter())
        .find(|tool| tool.name == name)?;
    Some(build(tool, arguments))
}

fn build(tool: &Tool, arguments: &Map<String, Value>) -> Result<Vec<String>> {
    if let Some(unknown) = arguments
        .keys()
        .find(|key| !tool.args.iter().any(|arg| arg.name == *key))
    {
        bail!("Unknown argument `{unknown}`");
    }
    let mut flags = Vec::new();
    let mut values = Vec::new();
    for arg in tool.args {
        match arguments.get(arg.name).filter(|value| !value.is_null()) {
            Some(value) => one(arg, value, &mut flags, &mut values)?,
            None => ensure!(!arg.required, "Missing argument `{}`", arg.name),
        }
    }
    let mut argv: Vec<String> = tool.command.iter().map(|word| (*word).to_owned()).collect();
    argv.extend(flags);
    if !values.is_empty() {
        argv.push("--".to_owned());
        argv.extend(values);
    }
    Ok(argv)
}
