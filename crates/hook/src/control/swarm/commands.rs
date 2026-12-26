//! The agent command of each swarm role, with its `--…-model` flag. The
//! board keeps only the full command, so older boards and older helpers
//! read it as before.
use super::StartArgs;
use anyhow::{Context, Result, ensure};
use terminator_core::{agents::command::with_model, swarm::prompts::PromptTask};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Commands {
    /// `None`: the user runs the lead.
    pub(super) lead: Option<String>,
    pub(super) worker: String,
    /// `None`: reviews use the worker command.
    pub(super) reviewer: Option<String>,
}

impl Commands {
    pub(super) fn of(args: &StartArgs) -> Result<Self> {
        let lead = given(Some(&args.lead));
        ensure!(
            lead.is_some() || args.lead_model.is_none(),
            "--lead-model needs a --lead command"
        );
        let worker = role("--worker-model", &args.worker, args.worker_model.as_deref())?;
        let reviewer = given(args.reviewer.as_deref())
            .or_else(|| args.reviewer_model.is_some().then_some(worker.as_str()))
            .map(|command| role("--reviewer-model", command, args.reviewer_model.as_deref()))
            .transpose()?;
        Ok(Self {
            lead: lead
                .map(|command| role("--lead-model", command, args.lead_model.as_deref()))
                .transpose()?,
            worker,
            reviewer,
        })
    }
}

fn given(command: Option<&str>) -> Option<&str> {
    command.map(str::trim).filter(|text| !text.is_empty())
}

fn role(flag: &str, command: &str, model: Option<&str>) -> Result<String> {
    match model {
        Some(model) => with_model(command, model).with_context(|| format!("{flag} {model:?}")),
        None => Ok(command.to_owned()),
    }
}

/// A background worker whose program is missing would fail every task.
pub(super) fn check_programs(worker: &str, reviewer: Option<&str>) -> Result<()> {
    for command in [Some(worker), reviewer].into_iter().flatten() {
        super::super::launch_env::check_background_program(command)?;
    }
    Ok(())
}

/// The placeholders of `swarm skill --role`.
pub(super) fn sample_task(actor: &str) -> PromptTask<'_> {
    PromptTask {
        board_id: "<BOARD_ID>",
        task_key: "<TASK_KEY>",
        actor,
        brief: "<BRIEF>",
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Cli, Command, program_args};
    use super::Commands;
    use clap::Parser;

    fn commands(flags: &[&str]) -> anyhow::Result<Commands> {
        let args: Vec<String> = ["start", "p", "--goal", "g"]
            .iter()
            .chain(flags)
            .map(|text| (*text).to_owned())
            .collect();
        let Command::Start(start) = Cli::try_parse_from(program_args(&args))?.command else {
            panic!("start");
        };
        Commands::of(&start)
    }

    #[test]
    fn each_role_takes_its_own_model() {
        let plain = commands(&[]).unwrap();
        assert_eq!(
            (plain.lead.as_deref(), plain.worker.as_str(), plain.reviewer),
            (Some("claude"), "claude", None)
        );
        let set = commands(&[
            "--lead-model",
            "opus",
            "--worker",
            "codex -m old",
            "--worker-model",
            "new",
            "--reviewer",
            "claude",
            "--reviewer-model",
            "sonnet",
        ])
        .unwrap();
        assert_eq!(set.lead.as_deref(), Some("claude --model opus"));
        assert_eq!(set.worker, "codex --model new");
        assert_eq!(set.reviewer.as_deref(), Some("claude --model sonnet"));
        // Without a reviewer command the reviewer is the worker's agent.
        let review = commands(&["--worker", "codex", "--reviewer-model", "x"]).unwrap();
        assert_eq!(review.worker, "codex");
        assert_eq!(review.reviewer.as_deref(), Some("codex --model x"));
    }

    #[test]
    fn a_model_that_cannot_apply_stops_the_start() {
        for flags in [
            ["--lead", "", "--lead-model", "opus"],
            ["--worker", "make work", "--worker-model", "opus"],
            ["--worker", "opencode", "--worker-model", "no-provider"],
            ["--worker", "gemini", "--worker-model", "x"],
            ["--worker", "claude", "--worker-model=-p", "--no-worktree"],
        ] {
            assert!(commands(&flags).is_err(), "{flags:?}");
        }
        // A custom command without a model flag is kept as typed.
        let custom = commands(&["--worker", "cd app && claude"]).unwrap();
        assert_eq!(custom.worker, "cd app && claude");
    }
}
