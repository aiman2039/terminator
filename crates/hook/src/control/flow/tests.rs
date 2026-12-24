use super::*;
use terminator_core::flow::{RunState, StepStatus};

const FLOW: &str = "version = 1\nname = \"n\"\n[[step]]\nid = \"build\"\ncommand = \"x\"\n[[step]]\nid = \"ok\"\ngate = \"Good?\"\nneeds = [\"build\"]\n";

/// A run folder whose runner (this test) holds the lock.
fn run_folder(gate: StepStatus) -> (tempfile::TempDir, control::RunnerLock) {
    run_folder_of(FLOW, "ok", gate)
}

/// A run folder of flow `text` whose step `gate` has status `status`, and
/// whose runner (this test) holds the lock.
pub(super) fn run_folder_of(
    text: &str,
    gate: &str,
    status: StepStatus,
) -> (tempfile::TempDir, control::RunnerLock) {
    let dir = tempfile::tempdir().unwrap();
    let mut state = RunState::new(&flow::parse(text).unwrap(), "n", "p");
    state.set(gate, status);
    std::fs::write(
        dir.path().join(STATE_FILE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
    let runner = control::hold_runner(dir.path()).unwrap();
    (dir, runner)
}

#[test]
fn approve_is_written_only_for_a_gate_that_waits() {
    let (dir, _runner) = run_folder(StepStatus::Running);
    control::answer_gate(dir.path(), "ok", GateAnswer::Approve).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(ANSWERS).join("ok")).unwrap(),
        control::APPROVE
    );
    control::answer_gate(dir.path(), "ok", GateAnswer::Reject).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join(ANSWERS).join("ok")).unwrap(),
        REJECT
    );
    // A gate without options takes no option.
    assert!(control::answer_gate(dir.path(), "ok", GateAnswer::Choose("ship")).is_err());
    // A command step, an unknown step, and a gate that does not wait.
    assert!(control::answer_gate(dir.path(), "build", GateAnswer::Approve).is_err());
    assert!(control::answer_gate(dir.path(), "../x", GateAnswer::Approve).is_err());
    let (waiting, _waiting_runner) = run_folder(StepStatus::Waiting);
    assert!(control::answer_gate(waiting.path(), "ok", GateAnswer::Approve).is_err());
    assert!(!waiting.path().join(ANSWERS).exists());
}

#[test]
fn run_names_cannot_be_paths_and_a_run_folder_is_made_once() {
    let data = tempfile::tempdir().unwrap();
    for bad in ["", "../x", "a/b", "a.toml", "-x y"] {
        assert!(new_run_dir(data.path(), bad).is_err(), "{bad}");
    }
    assert!(!data.path().join(RUN_DIR).join("a").exists());
    let dir = new_run_dir(data.path(), "plan-and_build1").unwrap();
    assert_eq!(dir, data.path().join(RUN_DIR).join("plan-and_build1"));
    assert!(dir.is_dir());
    // A second run with the same name is refused, so two runners never
    // share a folder.
    let error = new_run_dir(data.path(), "plan-and_build1").unwrap_err();
    assert!(error.to_string().contains("exists"), "{error:#}");
}

#[test]
fn flow_run_takes_an_optional_run_name() {
    let parse = |args: &[&str]| {
        Cli::try_parse_from(std::iter::once("flow").chain(args.iter().copied()))
            .map(|cli| cli.command)
    };
    assert!(matches!(
        parse(&["run", "p", "n"]),
        Ok(Command::Run { run_id: None, .. })
    ));
    let Ok(Command::Run { run_id, .. }) = parse(&["run", "p", "n", "--run", "n-7"]) else {
        panic!("--run is refused");
    };
    assert_eq!(run_id.as_deref(), Some("n-7"));
}

#[test]
fn status_shows_a_run_whose_runner_is_gone_as_stopped() {
    let (_data, dir, runner) = data_with_run(false);
    let value = wait::status(&dir).unwrap();
    assert_eq!(value["status"], "running");
    assert_eq!(value["steps"]["build"]["status"], "running");
    drop(runner);
    // A process that another test forks holds an inherited lock until its
    // exec: wait a moment for it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut value = wait::status(&dir).unwrap();
    while value["status"] == "running" && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
        value = wait::status(&dir).unwrap();
    }
    assert_eq!(value["status"], "stopped (runner gone)");
    assert_eq!(value["steps"]["build"]["status"], "cancelled");
}

#[test]
fn flow_has_no_command_that_starts_a_flow_without_run() {
    let parse = |args: &[&str]| {
        Cli::try_parse_from(std::iter::once("flow").chain(args.iter().copied()))
            .map(|cli| cli.command)
    };
    assert!(matches!(
        parse(&["check", "p", "n"]),
        Ok(Command::Check { .. })
    ));
    assert!(matches!(parse(&["run", "p", "n"]), Ok(Command::Run { .. })));
    assert!(parse(&["run", "p", "n", "--trust"]).is_err());
    assert!(parse(&["start", "p", "n"]).is_err());
}

/// A data folder with one run in which step `build` runs in session `s1`,
/// and the lock of its runner (this test).
fn data_with_run(ended: bool) -> (tempfile::TempDir, PathBuf, control::RunnerLock) {
    let data = tempfile::tempdir().unwrap();
    let dir = data.path().join(RUN_DIR).join("n-1");
    std::fs::create_dir_all(&dir).unwrap();
    let mut state = RunState::new(&flow::parse(FLOW).unwrap(), "n", "p");
    state.set("build", StepStatus::Running);
    state.steps.get_mut("build").unwrap().session = Some("s1".into());
    state.ended = ended;
    std::fs::write(dir.join(STATE_FILE), serde_json::to_vec(&state).unwrap()).unwrap();
    let runner = control::hold_runner(&dir).unwrap();
    (data, dir, runner)
}

#[test]
fn agent_commands_find_only_the_running_step_of_their_terminal() {
    let (data, dir, runner) = data_with_run(false);
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    assert_eq!(
        (own.step.as_str(), own.dir.as_path()),
        ("build", dir.as_path())
    );
    assert!(agent::own_step(data.path(), Some("other".into())).is_err());
    let (ended, _, _ended_runner) = data_with_run(true);
    assert!(agent::own_step(ended.path(), Some("s1".into())).is_err());
    // A run whose runner is gone has no running step for its agent.
    drop(runner);
    assert!(agent::own_step(data.path(), Some("s1".into())).is_err());
}

#[test]
fn ask_ends_when_the_runner_is_gone() {
    let (data, dir, runner) = data_with_run(false);
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    drop(runner);
    let error = agent::ask(&own, "Anyone?", std::time::Duration::from_secs(20)).unwrap_err();
    assert!(error.to_string().contains("gone"), "{error:#}");
    assert!(control::question(&dir, "build").is_none());
}

#[test]
fn context_names_the_run_the_step_and_the_needed_steps() {
    let (data, dir, _runner) = data_with_run(false);
    let mut state = control::read_state(&dir).unwrap();
    state.set("build", StepStatus::Done);
    state.set("ok", StepStatus::Running);
    state.steps.get_mut("ok").unwrap().session = Some("s2".into());
    std::fs::write(dir.join(STATE_FILE), serde_json::to_vec(&state).unwrap()).unwrap();
    let own = agent::own_step(data.path(), Some("s2".into())).unwrap();
    let context = agent::context(&own);
    assert_eq!(context["run"], "n-1");
    assert_eq!(context["step"], "ok");
    assert_eq!(context["needs"][0]["step"], "build");
    assert_eq!(context["needs"][0]["status"], "done");
    assert_eq!(context["needs"][0]["session"], "s1");
}

#[test]
fn report_is_recorded_for_the_runner_and_starts_nothing() {
    let (data, dir, _runner) = data_with_run(false);
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    assert!(agent::read_report(&dir, "build").is_none());
    agent::report(&own, false, Some(" tests fail "), &[]).unwrap();
    let report = agent::read_report(&dir, "build").unwrap();
    assert!(!report.done);
    assert_eq!(report.note.as_deref(), Some("tests fail"));
    agent::report(&own, true, None, &["docs/plan.md".into()]).unwrap();
    let report = agent::read_report(&dir, "build").unwrap();
    assert!(report.done);
    assert_eq!(report.outputs, ["docs/plan.md"]);
    // The state file is the runner's: a report does not change it.
    assert_eq!(
        control::read_state(&dir).unwrap().status("build"),
        StepStatus::Running
    );
}

#[test]
fn ask_waits_for_the_users_answer_and_returns_it() {
    let (data, dir, _runner) = data_with_run(false);
    // No open question: an answer is refused.
    assert!(control::answer_question(&dir, "build", "yes").is_err());
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    let asking = std::thread::spawn(move || {
        agent::ask(&own, "Use plan A?", std::time::Duration::from_secs(20))
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while control::question(&dir, "build").is_none() {
        assert!(std::time::Instant::now() < deadline, "no question");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        control::question(&dir, "build").as_deref(),
        Some("Use plan A?")
    );
    assert!(control::answer_question(&dir, "../x", "yes").is_err());
    control::answer_question(&dir, "build", "Yes, plan A").unwrap();
    let reply = asking.join().unwrap().unwrap();
    assert_eq!(reply["answer"], "Yes, plan A");
    assert!(control::question(&dir, "build").is_none());
}

#[test]
fn ask_without_an_answer_ends_with_an_error_and_removes_the_question() {
    let (data, dir, _runner) = data_with_run(false);
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    assert!(agent::ask(&own, "Anyone?", std::time::Duration::ZERO).is_err());
    assert!(control::question(&dir, "build").is_none());
    assert!(agent::ask(&own, "  ", std::time::Duration::ZERO).is_err());
}

/// A runner of [`FLOW`] in a new run folder of a data folder with no
/// daemon, and the flag that a signal sets.
pub(super) fn runner_without_daemon() -> (
    tempfile::TempDir,
    PathBuf,
    runner::Runner,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    runner_of(FLOW)
}

/// A runner of flow `text`, as [`runner_without_daemon`].
pub(super) fn runner_of(
    text: &str,
) -> (
    tempfile::TempDir,
    PathBuf,
    runner::Runner,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let data = tempfile::tempdir().unwrap();
    let dir = new_run_dir(data.path(), "n-1").unwrap();
    let project = Project {
        id: "p".into(),
        name: "p".into(),
        path: data.path().into(),
        layout: Value::Null,
    };
    let interrupted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let runner = runner::Runner::new(
        Paths::at(data.path().into()),
        project,
        (flow::parse(text).unwrap(), "n"),
        (dir.clone(), std::sync::Arc::clone(&interrupted)),
    );
    (data, dir, runner, interrupted)
}

#[test]
fn a_report_ends_its_step_while_the_daemon_does_not_answer() {
    let (_data, dir, mut runner, _interrupted) = runner_without_daemon();
    runner.running_command("build", "s1");
    // No daemon snapshot and no report: the step still runs.
    runner.poll_running();
    assert_eq!(runner.state().status("build"), StepStatus::Running);
    let own = agent::Own {
        dir: dir.clone(),
        step: "build".into(),
        racer: None,
        state: runner.state().clone(),
    };
    agent::report(&own, true, Some("All tests pass"), &[]).unwrap();
    runner.poll_running();
    let build = &runner.state().steps["build"];
    assert_eq!(build.status, StepStatus::Done);
    assert_eq!(build.note.as_deref(), Some("All tests pass"));
}

#[test]
fn a_signal_before_the_first_write_ends_the_run_with_a_state_file() {
    let (data, dir, runner, interrupted) = runner_without_daemon();
    // The signal came while the folder had no state file yet.
    assert!(!dir.join(STATE_FILE).exists());
    interrupted.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(runner.run().unwrap(), Outcome::Stopped));
    let view = control::read_run(&dir).unwrap();
    assert_eq!(view.status, control::RunStatus::Stopped);
    assert!(view.state.ended);
    // The tool window lists it, and Remove deletes it.
    let runs = control::recent_runs(data.path(), 10, &mut control::EndedRuns::new());
    assert_eq!(runs.len(), 1);
    control::remove(data.path(), &dir).unwrap();
    assert!(!dir.exists());
}

#[test]
fn mcp_has_no_flow_tool_for_the_users_side() {
    let args = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    for words in [
        &["run", "p", "n"][..],
        &["approve", "n-1", "ok"],
        &["reject", "n-1", "ok"],
        &["cancel", "n-1"],
        &["answer", "n-1", "build", "yes"],
        &["retry", "n-1", "build"],
        &["skill"],
    ] {
        let error = execute_args(&args(words)).err().unwrap();
        assert!(error.to_string().contains("not available"), "{error:#}");
    }
    for tool in [
        "flow_run",
        "flow_approve",
        "flow_answer",
        "flow_cancel",
        "flow_retry",
    ] {
        assert!(crate::mcp::tool_argv(tool, &serde_json::Map::new()).is_none());
    }
    let argv = crate::mcp::tool_argv(
        "flow_report",
        serde_json::json!({"result": "done", "note": "--session=x"})
            .as_object()
            .unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(argv, ["flow", "report", "--note=--session=x", "--", "done"]);
}

#[test]
fn mailbox_stores_messages_and_outputs_flow_into_context() {
    let (data, dir, _runner) = data_with_run(false);
    let sent = control::send_message(&dir, "build", "Please add unit tests").unwrap();
    assert_eq!(sent.seq, 1);
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    let inbox = agent::inbox(&own);
    assert_eq!(inbox["messages"][0]["text"], "Please add unit tests");
    // Path traversal in --output is refused.
    assert!(agent::report(&own, true, Some("ok"), &["../secret".into()]).is_err());
    agent::report(&own, true, Some("ok"), &["plan.md".into()]).unwrap();
    assert_eq!(
        agent::read_report(&dir, "build").unwrap().outputs,
        ["plan.md"]
    );
    // flow send is user-side only, not exposed via MCP.
    assert!(crate::mcp::tool_argv("flow_send", &serde_json::Map::new()).is_none());
    assert!(crate::mcp::tool_argv("flow_inbox", &serde_json::Map::new()).is_some());
}

#[test]
fn run_report_and_wait_and_events_work_on_ended_runs() {
    let (_data, dir, _runner) = data_with_run(true);
    let mut state = control::read_state(&dir).unwrap();
    state.set("build", StepStatus::Done);
    state.set("ok", StepStatus::Done);
    state.steps.get_mut("build").unwrap().note = Some("compiled cleanly".into());
    state.steps.get_mut("build").unwrap().started = Some(100);
    state.steps.get_mut("build").unwrap().finished = Some(142);
    std::fs::write(dir.join(STATE_FILE), serde_json::to_vec(&state).unwrap()).unwrap();

    flow::report::append_event(&dir, "run_started", None, Some("n"));
    flow::report::append_event(&dir, "step_done", Some("build"), None);
    let events = flow::report::read_events(&dir);
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, "step_done");

    let waited = wait::wait_run(&dir, "done", std::time::Duration::from_secs(1)).unwrap();
    assert_eq!(waited["status"], "done");
    let report = flow::report::write_run_report(&dir).unwrap();
    let md = std::fs::read_to_string(&report).unwrap();
    assert!(md.contains("compiled cleanly"), "{md}");
    assert!(md.contains("duration: 42s"), "{md}");
}

#[test]
fn propose_adds_dynamic_step_and_mcp_exposes_flow_propose() {
    let (data, dir, mut runner, _interrupted) = runner_without_daemon();
    let _lock = control::hold_runner(&dir).unwrap();
    runner.running_command("build", "s1");
    runner.save().unwrap();
    let own = agent::own_step(data.path(), Some("s1".into())).unwrap();
    agent::propose(
        &own,
        agent::ProposeInput {
            id: "extra".into(),
            command: "echo extra".into(),
            prompt: Some("Follow up".into()),
            cwd: None,
            worktree: Some("extra-wt".into()),
            needs: Vec::new(),
        },
    )
    .unwrap();
    runner.ingest_proposals();
    assert!(runner.flow.step("extra").is_some());
    let extra = &runner.state().steps["extra"];
    assert_eq!(extra.proposed_by.as_deref(), Some("build"));
    assert_eq!(extra.needs, ["build"]);
    let argv = crate::mcp::tool_argv(
        "flow_propose",
        serde_json::json!({
            "id": "lint",
            "command": "cargo clippy",
            "needs": ["build"]
        })
        .as_object()
        .unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        argv,
        [
            "flow",
            "propose",
            "--needs=build",
            "--",
            "lint",
            "cargo clippy"
        ]
    );
}

#[test]
fn start_job_step_flushes_running_state_immediately() {
    let text = r#"
version = 1
name = "Job"
[[step]]
id = "work"
command = "true"
prompt = "do work"
"#;
    let (_data, dir, mut runner, _interrupted) = runner_of(text);
    // Flush initial state so runner.changed starts false.
    runner.save().unwrap();
    assert!(!runner.changed);
    let step = runner.flow.step("work").unwrap().clone();
    let project = runner.project.clone();
    runner
        .start_job_step(&step, (&project, None), "true")
        .unwrap();
    runner.stop_jobs(None);
    let persisted = control::read_state(&dir).unwrap();
    assert_eq!(persisted.status("work"), StepStatus::Running);
    assert!(persisted.steps["work"].job.is_some());
}

#[test]
fn run_done_verifies_shell_objectives_and_keeps_manual_pending() {
    let text = r#"
version = 1
name = "Objectives"
[[step]]
id = "review"
gate = "Approve?"
[[objectives]]
label = "Passing check"
command = "printf 'ok'"
[[objectives]]
label = "Failing check"
command = "echo 'nope' >&2; exit 2"
[[objectives]]
label = "Manual check"
manual = true
"#;
    let (_data, dir, runner, _interrupted) = runner_of(text);
    let answer_dir = dir.clone();
    let responder = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if let Ok(state) = control::read_state(&answer_dir)
                && state.status("review") == StepStatus::Running
            {
                control::answer_gate(&answer_dir, "review", GateAnswer::Approve).unwrap();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("gate never reached Running");
    });
    let outcome = runner.run().unwrap();
    responder.join().unwrap();
    // Even with a failing objective, run outcome stays Done.
    assert_eq!(outcome, Outcome::Done);
    let state = control::read_state(&dir).unwrap();
    assert_eq!(
        control::RunStatus::of(&state, false),
        control::RunStatus::Done
    );
    assert_eq!(state.objectives.len(), 3);
    assert_eq!(state.objectives[0].status, flow::ObjectiveStatus::Passed);
    assert_eq!(state.objectives[0].note.as_deref(), Some("ok"));
    assert!(state.objectives[0].checked_at.is_some());
    assert_eq!(state.objectives[1].status, flow::ObjectiveStatus::Failed);
    assert_eq!(state.objectives[1].note.as_deref(), Some("nope"));
    assert!(state.objectives[1].checked_at.is_some());
    assert_eq!(state.objectives[2].status, flow::ObjectiveStatus::Pending);
    assert_eq!(state.objectives[2].checked_at, None);
}
