//! `terminator-hook swarm`: local Agent Swarm board CLI and worker pool runner.
//!
//! User-only commands (`start`, `stop`, `resume`, `limit`, `decide`, `reopen`,
//! `remove`) are never exposed through `terminator-hook mcp`. Agent-callable board
//! commands (`status`, `tasks`, `create`, `read`, `post`, `claim`, `renew`,
//! `complete`, `fail`, `block`, `unblock`, `escalate`, `events`, `wait`) are
//! shared between CLI and MCP through [`execute_args`].
mod actions;
mod commands;
mod notify;
mod recover;
mod remote;
mod remote_start;
#[cfg(test)]
mod remote_tests;
mod remote_work;
mod runner;
mod worker;

use super::{cli_paths, lookup::Ctl, remote_turn::DaemonLink};
use crate::output::Output;
use anyhow::{Result, bail, ensure};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use std::path::PathBuf;
use terminator_core::{
    Paths, Project, generations,
    swarm::{
        BoardConfig, CHANNEL_WORK, DEFAULT_LEASE_SECS, DEFAULT_WORKERS, MAX_LEASE_SECS,
        MAX_WORKERS, db, events, placement, prompts,
    },
    ui_preferences, worktrees,
};

const SKILL: &str = include_str!("../../../assets/swarm-skill.md");

#[derive(Parser)]
#[command(about = "Local Agent Swarm board: tasks, leases, threads, and worker pool")]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    runtime_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start a new swarm board and run its worker pool loop.
    Start(StartArgs),
    /// Stop a running swarm: ends the lead and worker agents and starts no new workers.
    Stop { board: String },
    /// Run a stopped swarm again: claimed tasks return to the queue and a
    /// new lead starts unless the old one is still running.
    Resume { board: String },
    /// Change the live maximum worker count (1..=16) for a swarm.
    Limit {
        board: String,
        #[arg(value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_WORKERS)))]
        count: u32,
    },
    /// Owner: answer an escalated decision task in the `decisions` channel.
    Decide {
        board: String,
        task: String,
        answer: String,
    },
    /// Owner: reopen a failed or blocked task back to `ready`.
    Reopen {
        board: String,
        task: String,
        #[arg(long)]
        note: Option<String>,
    },
    /// Remove a stopped swarm board folder.
    Remove { board: String },
    /// List swarm boards, optionally filtered by project ID or path.
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// Print the built-in swarm skill or a role starter prompt.
    Skill {
        #[arg(long, value_parser = ["lead", "worker", "reviewer"])]
        role: Option<String>,
    },
    /// Print full board config, runner status, cursor, and tasks.
    Status { board: String },
    /// List tasks on a board.
    Tasks(TasksArgs),
    /// Create one task (or batch from `--file plan.json`).
    Create(CreateArgs),
    /// Read one task and its full ordered thread.
    Read { board: String, task: String },
    /// Append a message to a task thread.
    Post(PostArgs),
    /// Atomically claim the next ready task whose `needs` are done.
    Claim(ClaimArgs),
    /// Extend the lease of a claimed task.
    Renew(RenewArgs),
    /// Mark a task done with an optional proof note.
    Complete(SettleArgs),
    /// Mark a task failed with an optional reason.
    Fail(SettleArgs),
    /// Block a task, release its claim, and post the question.
    Block(BlockArgs),
    /// Answer a blocked task and return it to `ready`.
    Unblock(UnblockArgs),
    /// Escalate a decision to the human owner in `decisions`.
    Escalate(EscalateArgs),
    /// Read board events strictly after a cursor.
    Events(EventsArgs),
    /// Wait until a matching board event arrives after `cursor`.
    Wait(WaitArgs),
}

#[derive(Args)]
struct StartArgs {
    /// Local project ID, path, or name.
    project: String,
    /// The swarm goal given to the Lead agent.
    #[arg(long)]
    goal: String,
    /// Optional human title for the board.
    #[arg(long)]
    name: Option<String>,
    /// Optional explicit board ID (letters, digits, '-', '_').
    #[arg(long)]
    board: Option<String>,
    /// Agent command for the Lead session (pass empty to run Lead manually).
    #[arg(long, default_value = "claude")]
    lead: String,
    /// Model of the Lead agent (claude, codex and cursor-agent commands).
    #[arg(long, value_name = "MODEL")]
    lead_model: Option<String>,
    /// Default agent command for worker tasks.
    #[arg(long, default_value = "claude")]
    worker: String,
    /// Model of the worker agents.
    #[arg(long, value_name = "MODEL")]
    worker_model: Option<String>,
    /// Optional separate agent command for reviewer tasks.
    #[arg(long)]
    reviewer: Option<String>,
    /// Model of the reviewer agents (without --reviewer: the worker's agent).
    #[arg(long, value_name = "MODEL")]
    reviewer_model: Option<String>,
    /// Maximum concurrent workers (1..=16).
    #[arg(long, default_value_t = DEFAULT_WORKERS, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_WORKERS)))]
    workers: u32,
    /// Task lease duration in seconds (30..=14400).
    #[arg(long, default_value_t = DEFAULT_LEASE_SECS, value_parser = clap::value_parser!(u64).range(30..=MAX_LEASE_SECS))]
    lease: u64,
    /// Disable automatic Git worktree creation per claimed task.
    #[arg(long)]
    no_worktree: bool,
    /// Verified remote agents that also take tasks (JSON list of targets).
    #[arg(long, value_name = "JSON")]
    remote: Option<String>,
}

#[derive(Args)]
pub(super) struct TasksArgs {
    pub(super) board: String,
    #[arg(long)]
    pub(super) channel: Option<String>,
    #[arg(long, value_parser = ["ready", "claimed", "blocked", "done", "failed"])]
    pub(super) state: Option<String>,
    #[arg(long)]
    pub(super) role: Option<String>,
    #[arg(long, value_name = "KEY=VALUE")]
    pub(super) label: Option<String>,
}

#[derive(Args)]
pub(super) struct CreateArgs {
    pub(super) board: String,
    #[arg(long)]
    pub(super) key: Option<String>,
    #[arg(long)]
    pub(super) text: Option<String>,
    #[arg(long)]
    pub(super) file: Option<PathBuf>,
    #[arg(long, default_value = CHANNEL_WORK)]
    pub(super) channel: String,
    #[arg(long, default_value = "worker")]
    pub(super) role: String,
    #[arg(long = "needs", value_name = "TASK")]
    pub(super) needs: Vec<String>,
    #[arg(long = "label", value_name = "KEY=VALUE")]
    pub(super) labels: Vec<String>,
    #[arg(long)]
    pub(super) actor: Option<String>,
}

#[derive(Args)]
pub(super) struct PostArgs {
    pub(super) board: String,
    pub(super) task: String,
    pub(super) text: String,
    #[arg(long)]
    pub(super) actor: Option<String>,
}

#[derive(Args)]
pub(super) struct ClaimArgs {
    pub(super) board: String,
    #[arg(long, default_value = CHANNEL_WORK)]
    pub(super) channel: String,
    #[arg(long)]
    pub(super) role: Option<String>,
    #[arg(long)]
    pub(super) actor: Option<String>,
    #[arg(long, default_value_t = DEFAULT_LEASE_SECS, value_parser = clap::value_parser!(u64).range(30..=MAX_LEASE_SECS))]
    pub(super) lease: u64,
}

#[derive(Args)]
pub(super) struct RenewArgs {
    pub(super) board: String,
    pub(super) task: String,
    #[arg(long)]
    pub(super) actor: Option<String>,
    #[arg(long, default_value_t = DEFAULT_LEASE_SECS, value_parser = clap::value_parser!(u64).range(30..=MAX_LEASE_SECS))]
    pub(super) lease: u64,
}

#[derive(Args)]
pub(super) struct SettleArgs {
    pub(super) board: String,
    pub(super) task: String,
    #[arg(long)]
    pub(super) note: Option<String>,
    #[arg(long)]
    pub(super) actor: Option<String>,
}

#[derive(Args)]
pub(super) struct BlockArgs {
    pub(super) board: String,
    pub(super) task: String,
    pub(super) reason: String,
    #[arg(long, default_value = "needs_input", value_parser = ["needs_input", "awaiting_approval"])]
    pub(super) kind: String,
    #[arg(long)]
    pub(super) actor: Option<String>,
}

#[derive(Args)]
pub(super) struct UnblockArgs {
    pub(super) board: String,
    pub(super) task: String,
    #[arg(long)]
    pub(super) answer: Option<String>,
    #[arg(long)]
    pub(super) actor: Option<String>,
}

#[derive(Args)]
pub(super) struct EscalateArgs {
    pub(super) board: String,
    #[arg(long)]
    pub(super) key: String,
    #[arg(long)]
    pub(super) question: String,
    #[arg(long)]
    pub(super) recommendation: Option<String>,
    #[arg(long)]
    pub(super) actor: Option<String>,
}

#[derive(Args)]
pub(super) struct EventsArgs {
    pub(super) board: String,
    #[arg(long, default_value_t = 0)]
    pub(super) after: i64,
    #[arg(long)]
    pub(super) channel: Option<String>,
    #[arg(long, value_name = "TYPES")]
    pub(super) types: Option<String>,
}

#[derive(Args)]
pub(super) struct WaitArgs {
    pub(super) board: String,
    #[arg(long, default_value_t = 0)]
    pub(super) after: i64,
    #[arg(long)]
    pub(super) channel: Option<String>,
    #[arg(long, value_name = "TYPES")]
    pub(super) types: Option<String>,
    #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub(super) timeout: u64,
}

fn program_args(args: &[String]) -> impl Iterator<Item = String> {
    std::iter::once("terminator-hook swarm".to_owned()).chain(args.iter().cloned())
}

pub fn run(args: &[String]) -> Result<()> {
    let cli = Cli::parse_from(program_args(args));
    match cli.command {
        Command::Skill { role } => {
            let text = match role.as_deref() {
                Some("lead") => {
                    prompts::lead_prompt("terminator-hook", "<BOARD_ID>", "<GOAL>", true)
                }
                Some("worker") => {
                    prompts::worker_prompt("terminator-hook", &commands::sample_task("worker-1"))
                }
                Some("reviewer") => prompts::reviewer_prompt(
                    "terminator-hook",
                    &commands::sample_task("reviewer-1"),
                ),
                _ => SKILL.to_owned(),
            };
            Output::text(&text);
            Ok(())
        }
        Command::Start(start) => {
            let paths = workspace(cli.data_dir, cli.runtime_dir)?;
            start_swarm(paths, start)
        }
        Command::Resume { board } => {
            let paths = workspace(cli.data_dir, cli.runtime_dir)?;
            resume_swarm(paths, &board)
        }
        _ => {
            Output::line(serde_json::to_string_pretty(&execute(cli)?)?);
            Ok(())
        }
    }
}

/// Executes an agent-safe swarm command from `terminator-hook mcp`.
/// User-only controls (`start`, `stop`, `limit`, `decide`, `reopen`, `remove`)
/// are rejected here.
pub(crate) fn execute_args(args: &[String]) -> Result<Value> {
    let cli = Cli::try_parse_from(program_args(args))?;
    ensure!(
        matches!(
            cli.command,
            Command::Status { .. }
                | Command::Tasks(_)
                | Command::Create(_)
                | Command::Read { .. }
                | Command::Post(_)
                | Command::Claim(_)
                | Command::Renew(_)
                | Command::Complete(_)
                | Command::Fail(_)
                | Command::Block(_)
                | Command::Unblock(_)
                | Command::Escalate(_)
                | Command::Events(_)
                | Command::Wait(_)
        ),
        "This swarm command is only available to the user"
    );
    execute(cli)
}

fn workspace(data_dir: Option<PathBuf>, runtime_dir: Option<PathBuf>) -> Result<Paths> {
    Ok(generations::workspace_paths(&cli_paths(
        data_dir,
        runtime_dir,
    )?)?)
}

fn project_of(paths: &Paths, name: &str) -> Result<Project> {
    let project = Ctl::project(&Ctl::snapshot(paths)?, name)?;
    ensure!(
        !project.path.starts_with("/__terminator_remote__"),
        "Agent Swarm requires a local project"
    );
    Ok(project)
}

fn start_swarm(paths: Paths, args: StartArgs) -> Result<()> {
    let project = project_of(&paths, &args.project)?;
    if ui_preferences::trust_answer(&paths.data, &project.path) == Some(false) {
        bail!("This project is not trusted; swarms stay off");
    }
    let commands = commands::Commands::of(&args)?;
    commands::check_programs(&commands.worker, commands.reviewer.as_deref())?;
    let remote = remote_start::select(&paths, &project, (args.remote.as_deref(), &commands))?;
    // Remote workers make worktrees on their own host. Local tasks still
    // check the local repository when their worktree is created.
    if !args.no_worktree && remote.is_empty() {
        worktrees::preflight(&project.path)?;
    }
    let now = terminator_core::now();
    let id = args.board.unwrap_or_else(|| format!("swarm-{now}"));
    let name = args
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    let config = BoardConfig {
        id: id.clone(),
        name,
        goal: args.goal,
        project_id: project.id.clone(),
        project_path: project.path.clone(),
        lead_command: commands.lead,
        worker_command: commands.worker,
        reviewer_command: commands.reviewer,
        max_workers: args.workers,
        lease_secs: args.lease,
        auto_worktree: !args.no_worktree,
        lead_session: None,
        created_at: now,
        ended: false,
    };
    let dir = db::create_board(&paths.data, &config)?;
    placement::set_workers(&db::open_db(&dir)?, &remote)?;
    let lock = events::hold_runner(&dir)?;
    run_board((paths, project), (config, dir), (lock, "started"))
}

fn run_board(
    (paths, project): (Paths, Project),
    (config, dir): (BoardConfig, PathBuf),
    (lock, how): (std::fs::File, &str),
) -> Result<()> {
    let link = Box::new(DaemonLink(paths.clone()));
    let pool = remote::Pool::open(&dir, &config, link)?;
    let interrupted = runner::interrupt_flag()?;
    Output::line_or_drop(format_args!("Swarm {}: {how}", config.id));
    runner::SwarmRunner::new(paths, project, (config, pool), (dir, interrupted)).run(lock)
}

fn resume_swarm(paths: Paths, board: &str) -> Result<()> {
    let dir = db::board_dir(&paths.data, board)?;
    let conn = db::open_db(&dir)?;
    let mut config = db::read_config(&conn)?;
    let project = project_of(&paths, &config.project_id)?;
    if ui_preferences::trust_answer(&paths.data, &project.path) == Some(false) {
        bail!("This project is not trusted; swarms stay off");
    }
    commands::check_programs(&config.worker_command, config.reviewer_command.as_deref())?;
    if config.auto_worktree && placement::workers(&conn)?.is_empty() {
        worktrees::preflight(&project.path)?;
    }
    // Hold the lock before touching the board, so a failed resume leaves
    // it as it was. `hold_runner` rides out brief status probes.
    let lock = events::hold_runner(&dir)
        .map_err(|_| anyhow::anyhow!("Swarm {board} is already running"))?;
    placement::read_all(&conn)?;
    events::clear_cancel(&dir)?;
    db::set_ended(&conn, false)?;
    config.ended = false;
    run_board((paths, project), (config, dir), (lock, "resumed"))
}

fn execute(cli: Cli) -> Result<Value> {
    let paths = workspace(cli.data_dir, cli.runtime_dir)?;
    match cli.command {
        Command::List { project } => Ok(json!({
            "boards": db::list_boards(&paths.data, project.as_deref()),
        })),
        Command::Stop { board } => {
            let dir = db::board_dir(&paths.data, &board)?;
            events::request_stop(&dir)?;
            Ok(json!({"board": board, "stopped": true}))
        }
        Command::Limit { board, count } => {
            let dir = db::board_dir(&paths.data, &board)?;
            events::set_pool_limit(&dir, count)?;
            Ok(json!({"board": board, "limit": count}))
        }
        Command::Decide {
            board,
            task,
            answer,
        } => actions::decide(&paths, &board, &task, &answer),
        Command::Reopen { board, task, note } => {
            actions::reopen(&paths, &board, &task, note.as_deref())
        }
        Command::Remove { board } => {
            db::remove_board(&paths.data, &board)?;
            Ok(json!({"board": board, "removed": true}))
        }
        Command::Status { board } => actions::status(&paths, &board),
        Command::Tasks(args) => actions::tasks(&paths, args),
        Command::Create(args) => actions::create(&paths, args),
        Command::Read { board, task } => actions::read(&paths, &board, &task),
        Command::Post(args) => actions::post(&paths, args),
        Command::Claim(args) => actions::claim(&paths, args),
        Command::Renew(args) => actions::renew(&paths, args),
        Command::Complete(args) => actions::settle(&paths, args, true),
        Command::Fail(args) => actions::settle(&paths, args, false),
        Command::Block(args) => actions::block(&paths, args),
        Command::Unblock(args) => actions::unblock(&paths, args),
        Command::Escalate(args) => actions::escalate(&paths, args),
        Command::Events(args) => actions::read_events(&paths, args),
        Command::Wait(args) => actions::wait(&paths, args),
        Command::Start(_) | Command::Resume { .. } | Command::Skill { .. } => {
            bail!("Handled directly")
        }
    }
}
