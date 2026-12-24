use super::{
    Draft, FlowError, ObjectiveStatus, Outcome, ProposedStep, RacerRun, RunState, STATE_FILE,
    StepKind, StepStatus,
    control::{GateAnswer, RunError, RunStatus, answer_gate, hold_runner, read_state},
    objectives::{run_shell_objective, verify_objective},
    parse,
    report::run_report_markdown,
};
use std::collections::BTreeMap;

const FLOW_WITH_OBJECTIVES: &str = r#"
version = 1
name = "Verify"

[inputs.target]
default = "hello world"

[[step]]
id = "build"
command = "echo build"

[[objectives]]
label = "Check target"
command = "echo {{inputs.target}}"

[[objectives]]
label = "Human sign-off"
manual = true
"#;

#[test]
fn objectives_parse_and_roundtrip_toml() {
    let flow = parse(FLOW_WITH_OBJECTIVES).unwrap();
    assert_eq!(flow.objectives.len(), 2);
    assert_eq!(flow.objectives[0].label, "Check target");
    assert_eq!(
        flow.objectives[0].command.as_deref(),
        Some("echo {{inputs.target}}")
    );
    assert!(!flow.objectives[0].manual);
    assert_eq!(flow.objectives[1].label, "Human sign-off");
    assert_eq!(flow.objectives[1].command, None);
    assert!(flow.objectives[1].manual);

    let toml = flow.to_toml().unwrap();
    assert!(toml.contains("[[objectives]]"), "{toml}");
    assert_eq!(parse(&toml).unwrap(), flow);

    let plain =
        parse("version = 1\nname = \"Plain\"\n[[step]]\nid = \"a\"\ncommand = \"x\"\n").unwrap();
    assert!(!plain.to_toml().unwrap().contains("objectives"));
    assert!(
        !Draft::from(&plain)
            .to_toml()
            .unwrap()
            .contains("objectives")
    );
}

#[test]
fn objectives_validation_rejects_invalid_entries() {
    let base = "version = 1\nname = \"V\"\n[[step]]\nid = \"a\"\ncommand = \"x\"\n";
    let empty_label = format!("{base}\n[[objectives]]\nlabel = \"  \"\nmanual = true\n");
    assert!(matches!(
        parse(&empty_label),
        Err(FlowError::Objective { index: 1, .. })
    ));

    let both =
        format!("{base}\n[[objectives]]\nlabel = \"x\"\ncommand = \"true\"\nmanual = true\n");
    assert!(matches!(
        parse(&both),
        Err(FlowError::Objective { index: 1, .. })
    ));

    let neither = format!("{base}\n[[objectives]]\nlabel = \"x\"\n");
    assert!(matches!(
        parse(&neither),
        Err(FlowError::Objective { index: 1, .. })
    ));

    let empty_cmd = format!("{base}\n[[objectives]]\nlabel = \"x\"\ncommand = \"   \"\n");
    assert!(matches!(
        parse(&empty_cmd),
        Err(FlowError::Objective { index: 1, .. })
    ));
}

#[test]
fn objectives_input_substitution_shell_quotes_values() {
    let flow = parse(FLOW_WITH_OBJECTIVES).unwrap();
    let values = BTreeMap::from([("target".to_owned(), "a; rm -rf /".to_owned())]);
    let filled = flow.with_values(&values).unwrap();
    assert_eq!(
        filled.objectives[0].command.as_deref(),
        Some("echo 'a; rm -rf /'")
    );

    let unknown = "version = 1\nname = \"V\"\n[[step]]\nid = \"a\"\ncommand = \"x\"\n\
                   [[objectives]]\nlabel = \"bad\"\ncommand = \"echo {{inputs.missing}}\"\n";
    assert!(matches!(parse(unknown), Err(FlowError::Placeholder { .. })));
}

#[test]
fn shell_objective_pass_and_fail() {
    let tmp = tempfile::tempdir().unwrap();
    let (status, note) = run_shell_objective(tmp.path(), "printf 'all green\\n'");
    assert_eq!(status, ObjectiveStatus::Passed);
    assert_eq!(note.as_deref(), Some("all green"));

    let (status, note) = run_shell_objective(tmp.path(), "echo 'boom' >&2; exit 3");
    assert_eq!(status, ObjectiveStatus::Failed);
    assert_eq!(note.as_deref(), Some("boom"));
}

#[test]
fn verify_objective_manual_toggle_and_never_changes_run_status() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let flow = parse(FLOW_WITH_OBJECTIVES)
        .unwrap()
        .with_values(&BTreeMap::from([("target".into(), "ok".into())]))
        .unwrap();
    let mut state = RunState::new(&flow, "verify", "proj");
    state.set("build", StepStatus::Done);
    state.ended = true;
    std::fs::write(
        run_dir.join(STATE_FILE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();

    // Shell objective passes.
    let updated = verify_objective(&run_dir, tmp.path(), 0, None).unwrap();
    assert_eq!(updated.status, ObjectiveStatus::Passed);
    assert_eq!(updated.note.as_deref(), Some("ok"));
    assert!(updated.checked_at.is_some());

    // Manual objective toggles Passed -> Failed -> Pending.
    let passed = verify_objective(&run_dir, tmp.path(), 1, Some(true)).unwrap();
    assert_eq!(passed.status, ObjectiveStatus::Passed);
    let failed = verify_objective(&run_dir, tmp.path(), 1, Some(false)).unwrap();
    assert_eq!(failed.status, ObjectiveStatus::Failed);
    assert!(failed.checked_at.is_some());

    // Failed objective never alters RunStatus or Flow::outcome.
    let reloaded = read_state(&run_dir).unwrap();
    assert_eq!(RunStatus::of(&reloaded, false), RunStatus::Done);
    assert_eq!(flow.outcome(&reloaded), Outcome::Done);

    let reset = verify_objective(&run_dir, tmp.path(), 1, None).unwrap();
    assert_eq!(reset.status, ObjectiveStatus::Pending);
    assert_eq!(reset.checked_at, None);

    assert!(matches!(
        verify_objective(&run_dir, tmp.path(), 99, None),
        Err(RunError::UnknownObjective(99))
    ));
}

#[test]
fn verify_objective_refuses_active_runner() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let flow = parse(FLOW_WITH_OBJECTIVES).unwrap();
    let state = RunState::new(&flow, "verify", "proj");
    std::fs::write(
        run_dir.join(STATE_FILE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();

    let _lock = hold_runner(&run_dir).unwrap();
    assert!(matches!(
        verify_objective(&run_dir, tmp.path(), 0, None),
        Err(RunError::Active)
    ));
    assert!(matches!(
        verify_objective(&run_dir, tmp.path(), 1, Some(true)),
        Err(RunError::Active)
    ));
}

#[test]
fn verify_objective_rejects_empty_non_manual_command_and_resets_manual_to_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("run");
    std::fs::create_dir_all(&run_dir).unwrap();
    let flow = parse(FLOW_WITH_OBJECTIVES).unwrap();
    let mut state = RunState::new(&flow, "verify", "proj");
    state.ended = true;
    state.objectives[0].command = Some("   ".into());
    state.objectives[1].status = ObjectiveStatus::Failed;
    state.objectives[1].note = Some("old note".into());
    state.objectives[1].checked_at = Some(123);
    std::fs::write(
        run_dir.join(STATE_FILE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();

    let empty = verify_objective(&run_dir, tmp.path(), 0, None).unwrap();
    assert_eq!(empty.status, ObjectiveStatus::Failed);
    assert_eq!(empty.note.as_deref(), Some("empty objective command"));
    assert!(empty.checked_at.is_some());

    let reset = verify_objective(&run_dir, tmp.path(), 1, None).unwrap();
    assert_eq!(reset.status, ObjectiveStatus::Pending);
    assert_eq!(reset.note, None);
    assert_eq!(reset.checked_at, None);
}

#[test]
fn proposed_step_substitutes_inputs_and_sets_agent_kind() {
    let text = r#"
version = 1
name = "Inputs"
[inputs.pkg]
default = "my pkg"
[[step]]
id = "plan"
command = "claude"
"#;
    let mut flow = parse(text).unwrap();
    let mut state = RunState::new(&flow, "inputs", "p");
    state.inputs.insert("pkg".into(), "my pkg".into());

    let id = flow
        .add_proposed(
            &mut state,
            ProposedStep {
                id: "fix".into(),
                command: "claude --tag {{inputs.pkg}}".into(),
                prompt: Some("Fix {{inputs.pkg}} now".into()),
                cwd: None,
                worktree: None,
                needs: vec!["plan".into()],
                proposed_by: "plan".into(),
            },
        )
        .unwrap();
    assert_eq!(id, "fix");
    let StepKind::Command {
        command, prompt, ..
    } = &flow.step("fix").unwrap().kind
    else {
        panic!("expected command step");
    };
    assert_eq!(command, "claude --tag 'my pkg'");
    assert_eq!(prompt.as_deref(), Some("Fix my pkg now"));
    assert_eq!(state.steps["fix"].agent_kind.as_deref(), Some("claude"));
}

#[test]
fn cancel_cancels_active_racers_and_clears_question_racer() {
    let text = r#"
version = 1
name = "Race"
[[step]]
id = "solve"
command = "claude"
count = 3
worktree = "try"
"#;
    let flow = parse(text).unwrap();
    let mut state = RunState::new(&flow, "race", "p");
    let step = state.steps.get_mut("solve").unwrap();
    step.status = StepStatus::Running;
    step.question = Some("Which?".into());
    step.question_racer = Some(2);
    step.racers = vec![
        RacerRun {
            index: 1,
            worktree: "try-1".into(),
            status: StepStatus::Done,
            ..Default::default()
        },
        RacerRun {
            index: 2,
            worktree: "try-2".into(),
            status: StepStatus::Running,
            waits_for: Some("hook".into()),
            ..Default::default()
        },
        RacerRun {
            index: 3,
            worktree: "try-3".into(),
            status: StepStatus::Waiting,
            waits_for: Some("slot".into()),
            ..Default::default()
        },
    ];
    state.cancel();
    let step = &state.steps["solve"];
    assert_eq!(step.status, StepStatus::Cancelled);
    assert_eq!(step.question, None);
    assert_eq!(step.question_racer, None);
    assert_eq!(step.racers[0].status, StepStatus::Done);
    assert_eq!(step.racers[1].status, StepStatus::Cancelled);
    assert_eq!(step.racers[1].waits_for, None);
    assert_eq!(step.racers[2].status, StepStatus::Cancelled);
    assert_eq!(step.racers[2].waits_for, None);
}

#[test]
fn report_uses_lowercase_status_labels() {
    let text = r#"
version = 1
name = "Report"
[[step]]
id = "solve"
command = "claude"
count = 2
worktree = "try"
"#;
    let flow = parse(text).unwrap();
    let mut state = RunState::new(&flow, "report", "p");
    let step = state.steps.get_mut("solve").unwrap();
    step.status = StepStatus::Done;
    step.racers = vec![
        RacerRun {
            index: 1,
            worktree: "try-1".into(),
            status: StepStatus::Done,
            ..Default::default()
        },
        RacerRun {
            index: 2,
            worktree: "try-2".into(),
            status: StepStatus::Failed,
            ..Default::default()
        },
    ];
    let md = run_report_markdown(std::path::Path::new("/tmp/r1"), &state, RunStatus::Done);
    assert!(md.contains("### `solve` — done"), "{md}");
    assert!(md.contains("`try-1`: done"), "{md}");
    assert!(md.contains("`try-2`: failed"), "{md}");
    assert!(!md.contains("Done"), "{md}");
    assert!(!md.contains("Failed"), "{md}");
}

#[test]
fn pick_gate_rejects_uncompleted_or_worktreeless_racer() {
    let text = r#"
version = 1
name = "Race"
[[step]]
id = "solve"
command = "claude"
count = 3
worktree = "try"
[[step]]
id = "choose"
gate = "Pick winner"
needs = ["solve"]
pick = "solve"
"#;
    let dir = tempfile::tempdir().unwrap();
    let _lock = hold_runner(dir.path()).unwrap();
    let flow = parse(text).unwrap();
    let mut state = RunState::new(&flow, "race", "p");
    state.steps.get_mut("solve").unwrap().racers = vec![
        RacerRun {
            index: 1,
            worktree: "try-1".into(),
            worktree_path: Some(dir.path().join("wt1")),
            status: StepStatus::Failed,
            ..Default::default()
        },
        RacerRun {
            index: 2,
            worktree: "try-2".into(),
            worktree_path: None,
            status: StepStatus::Done,
            ..Default::default()
        },
        RacerRun {
            index: 3,
            worktree: "try-3".into(),
            worktree_path: Some(dir.path().join("wt3")),
            status: StepStatus::Done,
            ..Default::default()
        },
    ];
    state.set("solve", StepStatus::Done);
    state.set("choose", StepStatus::Running);
    std::fs::write(
        dir.path().join(STATE_FILE),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();

    assert!(matches!(
        answer_gate(dir.path(), "choose", GateAnswer::Pick(1)),
        Err(RunError::UnpickableRacer(1))
    ));
    assert!(matches!(
        answer_gate(dir.path(), "choose", GateAnswer::Pick(2)),
        Err(RunError::UnpickableRacer(2))
    ));
    answer_gate(dir.path(), "choose", GateAnswer::Pick(3)).unwrap();
}
