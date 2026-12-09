use super::tests::{app_with_project, painted, project_with_flows, written};
use super::*;
use terminator_core::flow::{self, RacerRun, StepStatus};

const FLOW: &str = "version = 1\nname = \"Ship\"\n\
[[step]]\nid = \"plan\"\ncommand = \"claude\"\n\
[[step]]\nid = \"ok\"\ngate = \"Good?\"\nneeds = [\"plan\"]\n\
[[step]]\nid = \"build\"\ncommand = \"codex\"\nneeds = [\"ok\"]\n\
[[step]]\nid = \"docs\"\ncommand = \"claude\"\n";

/// Every text that one frame of the page draws in a main pane's width.
fn page(app: &mut App) -> Vec<String> {
    let ctx = egui::Context::default();
    let size = egui::vec2(1000.0, 700.0);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        },
        |ui| app.agent_track_view(ui),
    );
    output.textures_delta.clear();
    crate::app::tests::support::painted_strings(&output.shapes)
}

/// The number of Agent track tabs after the queued updates ran.
fn track_tabs(app: &mut App) -> usize {
    crate::app::tests::support::drain_updates(app, &egui::Context::default());
    let track = |tab: &Tab| {
        matches!(
            tab,
            Tab::Document {
                kind: crate::document_view::DocumentKind::Track,
                ..
            }
        )
    };
    app.open_tabs().filter(|(_, tab)| track(tab)).count()
}

fn run_at(dir: PathBuf) -> Run {
    let mut state = RunState::new(&flow::parse(FLOW).expect("flow"), "ship", "p");
    state.max_parallel = 2;
    Run {
        dir,
        state,
        gone: false,
    }
}

fn racer(index: u32, status: StepStatus) -> RacerRun {
    RacerRun {
        index,
        agent: None,
        worktree: format!("try-{index}"),
        worktree_path: None,
        status,
        session: Some(format!("s{index}")),
        note: None,
        waits_for: None,
        outputs: Vec::new(),
        added: None,
        deleted: None,
        exited: false,
        job: None,
    }
}

#[test]
fn a_running_step_has_a_lane_and_a_ready_step_waits_in_the_shared_pit() {
    let mut run = run_at(PathBuf::from("/runs/ship-1"));
    run.state.set("plan", StepStatus::Running);
    run.state.steps.get_mut("plan").expect("step").session = Some("s1".into());
    let board = track::board(&run);
    let lanes: Vec<&str> = board.lanes.iter().map(|lane| lane.step.as_str()).collect();
    assert_eq!(lanes, ["plan"]);
    assert_eq!(board.busy, 1);
    // "ok" starts after "plan": it is in that lane's pit. "docs" needs
    // nothing and waits only for a slot.
    assert_eq!(board.lanes[0].pit, [&"ok".to_owned()]);
    assert_eq!(board.pit, [&"docs".to_owned()]);
    assert_eq!(
        board.parts,
        ["Pit", "plan", "ok", "build", "docs", "Finish"]
    );
    assert!(board.lanes[0].place > 0.0 && board.lanes[0].place < 0.5);
}

#[test]
fn a_gate_that_waits_shows_in_the_lane_of_the_step_before_it() {
    let mut run = run_at(PathBuf::from("/runs/ship-1"));
    run.state.set("plan", StepStatus::Done);
    run.state.steps.get_mut("plan").expect("step").session = Some("s1".into());
    run.state.set("ok", StepStatus::Running);
    let board = track::board(&run);
    assert_eq!(board.lanes.len(), 1);
    let gate = board.lanes[0].gate.expect("gate in the lane");
    assert_eq!(gate.0, "ok");
    assert!(board.gates.is_empty(), "the gate shows one time");
    assert_eq!(board.busy, 0, "a gate is no agent");

    // After the gate, the next step starts: the done step's lane goes.
    run.state.set("ok", StepStatus::Done);
    run.state.set("build", StepStatus::Running);
    let board = track::board(&run);
    let lanes: Vec<&str> = board.lanes.iter().map(|lane| lane.step.as_str()).collect();
    assert_eq!(lanes, ["build"]);
}

#[test]
fn a_race_has_one_lane_for_each_racer_and_one_racer_asks() {
    let mut run = run_at(PathBuf::from("/runs/ship-1"));
    run.state.set("plan", StepStatus::Running);
    let step = run.state.steps.get_mut("plan").expect("step");
    step.racers = vec![
        racer(1, StepStatus::Running),
        racer(2, StepStatus::Running),
        racer(3, StepStatus::Failed),
    ];
    step.question = Some("Racer 2: A or B?".into());
    step.question_racer = Some(2);
    let board = track::board(&run);
    assert_eq!(board.lanes.len(), 3);
    assert_eq!(board.busy, 2);
    let asks: Vec<bool> = board.lanes.iter().map(track::Lane::asks).collect();
    assert_eq!(asks, [false, true, false]);
    assert_eq!(board.lanes[2].session(), Some(&"s3".to_owned()));
}

#[test]
fn only_live_runs_of_the_project_are_on_the_track() {
    let live = run_at(PathBuf::from("/runs/ship-2"));
    let mut ended = run_at(PathBuf::from("/runs/ship-1"));
    ended.state.ended = true;
    let mut other = run_at(PathBuf::from("/runs/ship-3"));
    other.state.project = "other".into();
    let runs = [live, ended, other];
    let shown = track::live_runs(&runs, Some("p"));
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].dir, PathBuf::from("/runs/ship-2"));
    assert!(track::live_runs(&runs, None).is_empty());
}

#[test]
fn agent_track_page_shows_the_lanes_the_limit_and_the_gate() {
    let project = project_with_flows();
    let (mut app, received, data) = app_with_project(project.path());
    let mut run = run_at(data.path().join("flows").join("ship-1"));
    run.state.set("plan", StepStatus::Done);
    run.state.steps.get_mut("plan").expect("step").session = Some("s1".into());
    run.state.set("ok", StepStatus::Running);
    run.state.set("docs", StepStatus::Running);
    app.flows.set_runs(vec![run]);
    let text = page(&mut app);
    for label in [
        "Agent track",
        "Ship",
        "Agents 1 of 2",
        "Good?",
        "Approve",
        "Ship › ok",
    ] {
        assert!(text.iter().any(|line| line == label), "{label}: {text:?}");
    }
    // Painting the page starts nothing and types nothing.
    assert!(received.try_recv().is_err());
    assert!(app.post_create.by_tab.is_empty());
}

#[test]
fn a_long_failure_note_takes_at_most_two_rows_in_the_lane() {
    let note = "No agent hook report in 120 seconds. ".repeat(8);
    let ctx = egui::Context::default();
    let mut rows = (0, false);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let galley = track_page::state_galley(ui, &note, egui::Color32::RED);
        rows = (galley.rows.len(), galley.elided);
    });
    output.textures_delta.clear();
    assert_eq!(rows, (2, true), "two rows, and the rest on hover");
}

#[test]
fn agent_track_page_says_when_no_flow_runs() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    app.flows.set_runs(Vec::new());
    let text = page(&mut app);
    assert!(
        text.iter().any(|line| line.starts_with("No flow runs now")),
        "{text:?}"
    );
}

#[test]
fn limit_click_writes_only_the_limit_file() {
    let project = project_with_flows();
    let (mut app, received, data) = app_with_project(project.path());
    let dir = data.path().join("flows").join("ship-1");
    std::fs::create_dir_all(&dir).expect("dir");
    let run = run_at(dir.clone());
    std::fs::write(
        dir.join("state.json"),
        serde_json::to_vec(&run.state).expect("json"),
    )
    .expect("state");
    let _runner = flow::control::hold_runner(&dir).expect("lock");
    app.apply_flow_act(panel::Act::Limit(dir.clone(), 3));
    assert_eq!(written(&dir.join(flow::control::LIMIT)).trim(), "3");
    assert!(received.try_recv().is_err(), "no terminal");
    assert!(app.post_create.by_tab.is_empty());
}

#[test]
fn flows_header_and_menu_open_the_agent_track() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    assert!(crate::icons::is_ui_icon("Gauge"));
    let ctx = egui::Context::default();
    let text = painted(&ctx, |ui| app.flow_menu_items(ui));
    assert!(text.iter().any(|line| line == "Agent track"), "{text:?}");
    assert_eq!(track_tabs(&mut app), 0);
    app.apply_flow_act(panel::Act::Track);
    assert_eq!(track_tabs(&mut app), 1);
    // The tab stays when the app goes to another page, and a second open
    // shows the same tab.
    app.hide_center_overlay();
    app.open_agent_track();
    assert_eq!(track_tabs(&mut app), 1);
    assert_eq!(app.center, CenterPage::Workspace);
}

#[test]
fn agent_track_tab_round_trips_at_layout_v15() {
    let track = Tab::Document {
        path: "/tmp/project".into(),
        kind: crate::document_view::DocumentKind::Track,
    };
    assert_eq!(track.layout_version(), 15);
    let mut workspace = Workspace::empty();
    workspace.add("track-tab".into(), track.clone());
    let loaded = Workspace::load(serde_json::to_value(&workspace).unwrap()).unwrap();
    assert_eq!(loaded.version, 15);
    assert_eq!(loaded.active_pane(), Some(&track));
}
