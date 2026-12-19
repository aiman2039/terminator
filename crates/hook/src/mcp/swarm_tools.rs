//! Agent-safe MCP tools for local Agent Swarm boards (`terminator-hook swarm`).
//! User-only commands (`start`, `stop`, `limit`, `decide`, `reopen`, `remove`)
//! are intentionally excluded.
use super::tools::{Arg, Kind, Tool, opt, req};

use Kind::{Integer, Option as Opt, OptionChoice, OptionList, Positional};

const BOARD: Arg = req("board", Positional, "Swarm board ID");
const TASK: Arg = req("task", Positional, "Task key");
const ACTOR: Arg = opt(
    "actor",
    Opt("--actor"),
    "Agent actor name (e.g. lead, worker-1)",
);

pub(super) const SWARM_TOOLS: &[Tool] = &[
    Tool {
        name: "swarm_status",
        command: &["swarm", "status"],
        about: "Swarm board config, runner status, latest cursor, and tasks.",
        args: &[BOARD],
    },
    Tool {
        name: "swarm_tasks",
        command: &["swarm", "tasks"],
        about: "List tasks on a swarm board with optional channel, state, role, or label filters.",
        args: &[
            BOARD,
            opt(
                "channel",
                Opt("--channel"),
                "Channel name (work or decisions)",
            ),
            opt(
                "state",
                OptionChoice(
                    "--state",
                    &["ready", "claimed", "blocked", "done", "failed"],
                ),
                "Task state filter",
            ),
            opt(
                "role",
                Opt("--role"),
                "Role filter (worker, reviewer, decision)",
            ),
            opt("label", Opt("--label"), "Label filter as KEY=VALUE"),
        ],
    },
    Tool {
        name: "swarm_create",
        command: &["swarm", "create"],
        about: "Create a task on a swarm board with optional `needs` dependencies and labels.",
        args: &[
            BOARD,
            req(
                "key",
                Opt("--key"),
                "Unique task key (a-z, 0-9, '-' or '_')",
            ),
            req(
                "text",
                Opt("--text"),
                "Task brief with scope and verification command",
            ),
            opt("channel", Opt("--channel"), "Channel name (default: work)"),
            opt("role", Opt("--role"), "Role (worker or reviewer)"),
            opt(
                "needs",
                OptionList("--needs"),
                "Task keys that must finish first",
            ),
            opt("labels", OptionList("--label"), "Labels as KEY=VALUE"),
            ACTOR,
        ],
    },
    Tool {
        name: "swarm_read",
        command: &["swarm", "read"],
        about: "Read one swarm task and its full ordered message thread.",
        args: &[BOARD, TASK],
    },
    Tool {
        name: "swarm_post",
        command: &["swarm", "post"],
        about: "Post a plan, progress note, or reply into a swarm task thread.",
        args: &[BOARD, TASK, req("text", Positional, "Message text"), ACTOR],
    },
    Tool {
        name: "swarm_claim",
        command: &["swarm", "claim"],
        about: "Atomically claim the next ready task whose `needs` are done.",
        args: &[
            BOARD,
            opt("channel", Opt("--channel"), "Channel name (default: work)"),
            opt(
                "role",
                Opt("--role"),
                "Optional role filter (worker or reviewer)",
            ),
            ACTOR,
            opt(
                "lease",
                Integer("--lease"),
                "Lease duration in seconds (30..=14400)",
            ),
        ],
    },
    Tool {
        name: "swarm_renew",
        command: &["swarm", "renew"],
        about: "Extend the lease on a task you currently hold.",
        args: &[
            BOARD,
            TASK,
            ACTOR,
            opt(
                "lease",
                Integer("--lease"),
                "Lease duration in seconds (30..=14400)",
            ),
        ],
    },
    Tool {
        name: "swarm_complete",
        command: &["swarm", "complete"],
        about: "Mark a swarm task done with a summary and proof.",
        args: &[
            BOARD,
            TASK,
            opt("note", Opt("--note"), "Completion summary and proof"),
            ACTOR,
        ],
    },
    Tool {
        name: "swarm_fail",
        command: &["swarm", "fail"],
        about: "Mark a swarm task failed with the reason.",
        args: &[
            BOARD,
            TASK,
            opt("note", Opt("--note"), "Failure reason"),
            ACTOR,
        ],
    },
    Tool {
        name: "swarm_block",
        command: &["swarm", "block"],
        about: "Block a swarm task, release its claim, and post a question.",
        args: &[
            BOARD,
            TASK,
            req("reason", Positional, "One-line question or blocker"),
            opt(
                "kind",
                OptionChoice("--kind", &["needs_input", "awaiting_approval"]),
                "Block kind",
            ),
            ACTOR,
        ],
    },
    Tool {
        name: "swarm_unblock",
        command: &["swarm", "unblock"],
        about: "Answer a blocked task and return it to the ready queue.",
        args: &[
            BOARD,
            TASK,
            opt(
                "answer",
                Opt("--answer"),
                "Concrete answer to unblock the task",
            ),
            ACTOR,
        ],
    },
    Tool {
        name: "swarm_escalate",
        command: &["swarm", "escalate"],
        about: "Escalate a decision to the human owner in the `decisions` channel.",
        args: &[
            BOARD,
            req("key", Opt("--key"), "Unique decision key"),
            req(
                "question",
                Opt("--question"),
                "Question for the human owner",
            ),
            opt(
                "recommendation",
                Opt("--recommendation"),
                "Optional recommendation",
            ),
            ACTOR,
        ],
    },
    Tool {
        name: "swarm_wait",
        command: &["swarm", "wait"],
        about: "Wait for board task events strictly after a cursor without polling.",
        args: &[
            BOARD,
            opt("after", Integer("--after"), "Last seen event cursor"),
            opt("channel", Opt("--channel"), "Optional channel filter"),
            opt("types", Opt("--types"), "Comma-separated event types"),
            opt(
                "timeout",
                Integer("--timeout"),
                "Timeout in seconds (1..=3600)",
            ),
        ],
    },
];
