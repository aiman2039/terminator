//! The parallel limit, the step time limit and the racer files.
use super::{agent::REPORTS, retry::clear_answers, tests::runner_of, *};
use std::time::{Duration, Instant};
use terminator_core::flow::{RunState, StepStatus, control::QUESTIONS, control::REPLIES};

const THREE: &str = "version = 1\nname = \"n\"\n\
    [[step]]\nid = \"a\"\ncommand = \"x\"\n\
    [[step]]\nid = \"b\"\ncommand = \"x\"\n\
    [[step]]\nid = \"c\"\ncommand = \"x\"\n\
    [[step]]\nid = \"ok\"\ngate = \"Good?\"\n";

#[test]
fn a_step_with_no_free_slot_waits_and_a_gate_takes_no_slot() {
    let (_data, _dir, runner, _interrupted) = runner_of(THREE);
    let mut runner = runner.with_limits(2, None);
    runner.running_command("a", "s1");
    runner.running_command("b", "s2");
    assert_eq!(runner.busy(), 2);
    runner.start_ready();
    let state = runner.state();
    // The third agent has no slot: it starts nothing and shows why.
    assert_eq!(state.status("c"), StepStatus::Waiting);
    let waits = state.steps["c"].waits_for.as_deref().unwrap_or_default();
    assert!(waits.contains("limit 2"), "{waits}");
    // A gate waits for the user, not for a slot.
    assert_eq!(state.status("ok"), StepStatus::Running);
    assert_eq!(state.max_parallel, 2);
    assert_eq!(runner.busy(), 2);
}

#[test]
fn flow_limit_changes_the_limit_of_a_live_run_only() {
    let (_data, dir, mut runner, _interrupted) = runner_of(THREE);
    runner.save().unwrap();
    // No runner lock: nothing reads this run, so the limit is refused.
    assert!(control::set_limit(&dir, 3).is_err());
    let _lock = control::hold_runner(&dir).unwrap();
    assert!(control::set_limit(&dir, 0).is_err());
    assert!(control::set_limit(&dir, 17).is_err());
    control::set_limit(&dir, 1).unwrap();
    runner.running_command("a", "s1");
    runner.start_ready();
    assert_eq!(runner.limit, 1);
    assert_eq!(runner.state().max_parallel, 1);
    assert_eq!(runner.state().status("b"), StepStatus::Waiting);
}

#[test]
fn a_step_is_overdue_only_with_a_step_time_limit() {
    let (_data, _dir, runner, _interrupted) = runner_of(THREE);
    let long_ago = Instant::now()
        .checked_sub(Duration::from_mins(2))
        .unwrap_or_else(Instant::now);
    assert!(runner.overdue(long_ago).is_none());
    let runner = runner.with_limits(4, Some(Duration::from_mins(1)));
    let note = runner.overdue(long_ago).unwrap_or_default();
    assert!(note.contains("1 minutes"), "{note}");
    assert!(runner.overdue(Instant::now()).is_none());
}

#[test]
fn silent_commands_time_out_even_without_a_daemon_snapshot() {
    use super::progress::{Phase, Wait};
    let (_data, _dir, mut runner, _interrupted) = runner_of(THREE);
    let since = Instant::now()
        .checked_sub(Duration::from_secs(121))
        .unwrap();
    let wait = Wait::Starting { prompted: false };
    assert!(runner.pending_error(&wait, Instant::now()).is_none());
    runner.running_command("a", "s1");
    runner
        .phases
        .insert("a".into(), (Phase::Command(wait.clone()), since));
    runner.poll_running();
    assert_eq!(runner.state().status("a"), StepStatus::Failed);
    assert!(
        runner.state().steps["a"]
            .note
            .as_deref()
            .unwrap()
            .contains("flow report")
    );
    runner.step_limit = Some(Duration::from_mins(5));
    assert!(runner.pending_error(&wait, since).is_none());
    assert!(
        runner
            .pending_error(&Wait::Starting { prompted: true }, since)
            .is_some()
    );
}

#[test]
fn asking_for_input_keeps_a_silent_shell_step_alive() {
    use super::progress::{Phase, Wait};
    let (_data, dir, mut runner, _interrupted) = runner_of(THREE);
    runner.running_command("a", "s1");
    runner.phases.insert(
        "a".into(),
        (
            Phase::Command(Wait::Starting { prompted: false }),
            Instant::now()
                .checked_sub(Duration::from_secs(121))
                .unwrap(),
        ),
    );
    control::write(&dir, QUESTIONS, "a", b"Proceed?").unwrap();
    runner.sync_questions();
    runner.poll_running();
    assert_eq!(runner.state().status("a"), StepStatus::Running);
}

#[test]
fn retry_removes_the_reports_and_questions_of_each_racer() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (REPORTS, "build"),
        (REPORTS, "build.racer-1"),
        (REPORTS, "build.racer-5"),
        (QUESTIONS, "build.racer-2"),
        (REPLIES, "build.racer-2"),
    ];
    for (folder, name) in files {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        std::fs::write(dir.path().join(folder).join(name), "x").unwrap();
    }
    // Another step's files stay.
    std::fs::write(dir.path().join(REPORTS).join("builder"), "x").unwrap();
    clear_answers(dir.path(), "build");
    for (folder, name) in files {
        assert!(!dir.path().join(folder).join(name).exists(), "{name}");
    }
    assert!(dir.path().join(REPORTS).join("builder").exists());
}

#[test]
fn a_racer_file_name_is_never_a_step_id() {
    let key = control::racer_key("build", Some(1));
    assert_eq!(key, "build.racer-1");
    assert_eq!(control::racer_key("build", None), "build");
    // A step ID has no '.': no flow can name a step like a racer file.
    let text = format!("version = 1\nname = \"n\"\n[[step]]\nid = \"{key}\"\ncommand = \"x\"\n");
    assert!(flow::parse(&text).is_err());
}

#[test]
fn an_answer_goes_to_the_racer_whose_question_shows() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = RunState::new(&flow::parse(THREE).unwrap(), "n", "p");
    state.set("a", StepStatus::Running);
    let step = state.steps.get_mut("a").unwrap();
    step.question = Some("Racer 2: A or B?".into());
    step.question_racer = Some(2);
    std::fs::write(
        dir.path().join(STATE_FILE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();
    let _lock = control::hold_runner(dir.path()).unwrap();
    // Racer 1 did not ask: only racer 2 has a question file.
    control::write(dir.path(), QUESTIONS, "a.racer-2", b"A or B?").unwrap();
    control::answer_question(dir.path(), "a", "B").unwrap();
    let reply = |name: &str| std::fs::read_to_string(dir.path().join(REPLIES).join(name));
    assert_eq!(reply("a.racer-2").unwrap(), "B");
    assert!(reply("a").is_err());
    assert!(reply("a.racer-1").is_err());
}
