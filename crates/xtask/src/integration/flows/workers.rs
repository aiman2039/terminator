//! More than one worker: the parallel limit with `flow limit`, and a race
//! whose racers each ask a question, with the pick gate, the mailbox and a
//! proposed step. Run after the worktree case: the project is a Git
//! repository with one commit by then.
use super::{Case, bin, is, read_state, until, wait_child};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::PathBuf, time::Duration};
use terminator_core::{flow::FLOW_DIR, quote};

/// Three steps with no order: each one works until the file `go` is there.
const LIMIT: &str = r#"version = 1
name = "Limit"

[[step]]
id = "a"
command = "while [ ! -f go ]; do sleep 0.2; done; HOOK flow report done"

[[step]]
id = "b"
command = "while [ ! -f go ]; do sleep 0.2; done; HOOK flow report done"

[[step]]
id = "c"
command = "while [ ! -f go ]; do sleep 0.2; done; HOOK flow report done"
"#;

/// Two racers that each ask, a pick gate, and a step in the winner's
/// worktree that reads its mailbox and proposes one more step.
const RACE: &str = r#"version = 1
name = "Race"

[[step]]
id = "race"
worktree = "racewt"
count = 2
command = "HOOK flow ask 'Which?' > answer.json; HOOK flow report done --note raced"

[[step]]
id = "choose"
gate = "Which racer?"
pick = "race"
needs = ["race"]

[[step]]
id = "after"
needs = ["choose"]
command = "HOOK flow inbox > inbox.json; HOOK flow propose extra \"HOOK flow report done --note proposed\"; HOOK flow report done"
"#;

impl Case<'_> {
    fn write_worker_flow(&self, file: &str, text: &str) -> Result<()> {
        let hook = quote(&bin().join("terminator-hook").to_string_lossy());
        let text = text.replace("HOOK", &hook);
        Ok(fs::write(
            self.root.join(FLOW_DIR).join(format!("{file}.toml")),
            text,
        )?)
    }

    /// With `--max-parallel 1` one step runs and the others wait for a
    /// slot. `flow limit` lets one more start; the run ends as done.
    pub(super) fn parallel_limit_holds_steps_until_a_slot_is_free(&self) -> Result<()> {
        self.write_worker_flow("limit", LIMIT)?;
        let _ = fs::remove_file(self.root.join("go"));
        let more = ["--max-parallel", "1"];
        let (mut runner, dir) = self.spawn_run_with("limit", ("limit-1", &more), |state| {
            is(state, "/steps/a/status", "running")
        })?;
        let running = |state: &Value| {
            ["a", "b", "c"]
                .iter()
                .filter(|step| is(state, &format!("/steps/{step}/status"), "running"))
                .count()
        };
        // Some runner ticks later the limit still holds.
        std::thread::sleep(Duration::from_secs(2));
        let state = read_state(&dir)?;
        ensure!(running(&state) == 1, "The limit of 1 did not hold: {state}");
        ensure!(
            state
                .pointer("/steps/b/waits_for")
                .and_then(Value::as_str)
                .is_some_and(|text| text.contains("limit 1")),
            "A step with no slot does not say why it waits: {state}"
        );
        ensure!(
            self.flow(&["limit", "limit-1", "0"]).is_err(),
            "A limit of 0 was taken"
        );
        self.flow(&["limit", "limit-1", "2"])?;
        until(20, "the second slot", || {
            Ok((running(&read_state(&dir)?) == 2).then_some(()))
        })?;
        std::thread::sleep(Duration::from_secs(2));
        let state = read_state(&dir)?;
        ensure!(
            running(&state) == 2 && state.pointer("/max_parallel") == Some(&Value::from(2)),
            "The limit of 2 did not hold: {state}"
        );
        fs::write(self.root.join("go"), "")?;
        let status = wait_child(&mut runner.0, Duration::from_mins(1))?;
        ensure!(status.success(), "The limited run did not end as done");
        Ok(())
    }

    /// Each racer's question gets its own answer; the pick gate chooses
    /// racer 2; the next step runs in that worktree, reads its mailbox and
    /// proposes a step that the runner starts.
    pub(super) fn race_asks_for_each_racer_then_picks_and_proposes(&self) -> Result<()> {
        self.write_worker_flow("race", RACE)?;
        let run = "race-1";
        let (mut runner, dir) = self.spawn_run("race", run, |state| {
            is(state, "/steps/race/status", "running")
        })?;
        let question = |want: &str| {
            until(40, want, || {
                let state = read_state(&dir)?;
                Ok(is(&state, "/steps/race/question", want).then_some(()))
            })
            .with_context(|| format!("state: {}", read_state(&dir).unwrap_or_default()))
        };
        question("Racer 1: Which?")?;
        self.flow(&["answer", run, "race", "one"])?;
        question("Racer 2: Which?")?;
        self.flow(&["answer", run, "race", "two"])?;
        until(40, "the pick gate", || {
            Ok(is(&read_state(&dir)?, "/steps/choose/status", "running").then_some(()))
        })?;
        let state = read_state(&dir)?;
        let worktree = |racer: usize| -> Result<PathBuf> {
            let pointer = format!("/steps/race/racers/{racer}/worktree_path");
            let path = state.pointer(&pointer).and_then(Value::as_str);
            Ok(PathBuf::from(path.context("no racer worktree")?))
        };
        for (racer, want) in [(0, "one"), (1, "two")] {
            let file = worktree(racer)?.join("answer.json");
            let text = fs::read(&file).with_context(|| format!("{}: {state}", file.display()))?;
            let answer: Value = serde_json::from_slice(&text)?;
            ensure!(
                is(&answer, "/answer", want),
                "Racer {} got the answer of the other racer: {answer}",
                racer.saturating_add(1)
            );
        }
        ensure!(
            self.flow(&["approve", run, "choose"]).is_err(),
            "A pick gate took an approve with no pick"
        );
        // The mailbox takes a message for a step that waits.
        self.flow(&["send", run, "after", "Use the winner"])?;
        self.flow(&["approve", run, "choose", "--pick", "2"])?;
        let status = wait_child(&mut runner.0, Duration::from_mins(1))?;
        let state = read_state(&dir)?;
        ensure!(
            status.success(),
            "The race run did not end as done: {state}"
        );
        ensure!(
            is(&state, "/steps/extra/status", "done")
                && is(&state, "/steps/extra/proposed_by", "after")
                && is(&state, "/steps/extra/note", "proposed"),
            "The proposed step did not run: {state}"
        );
        // The step after the gate ran in the worktree of racer 2.
        let file = worktree(1)?.join("inbox.json");
        let text = fs::read(&file).with_context(|| format!("{}: {state}", file.display()))?;
        let inbox: Value = serde_json::from_slice(&text)?;
        ensure!(
            is(&inbox, "/messages/0/text", "Use the winner"),
            "The mailbox message did not arrive in the winner's worktree: {inbox}"
        );
        ensure!(
            !worktree(0)?.join("inbox.json").exists(),
            "The step after the pick ran in the worktree that lost"
        );
        Ok(())
    }
}
