use super::model::{Node, draft_of, free_id, graph_of, input, output, plan_text, starter};
use super::*;
use crate::flows::tests::{app_with_project, project_with_flows};
use terminator_core::flow::{self, FLOW_DIR, StepKind};

const FLOW: &str = r#"
version = 1
name = "Plan and build"
rules = "Obey AGENTS.md."

[[step]]
id = "plan"
command = "claude"
prompt = "Write the plan."
worktree = "plan"

[[step]]
id = "approve"
gate = "Is the plan correct?"
needs = ["plan"]

[[step]]
id = "build"
command = "codex 'Do it.'"
cwd = "crates/app"
needs = ["approve"]
at = [900, 40]
"#;

pub(super) type Painted = Vec<(egui::Pos2, String)>;

/// One frame of the editor tab of `path` in a wide pane, with pointer
/// `events`; gives the painted text with its place.
fn frame(app: &mut App, ctx: &egui::Context, path: &Path, events: Vec<egui::Event>) -> Painted {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 1000.0),
            )),
            events,
            ..Default::default()
        },
        |ui| app.flow_editor_view(ui, path),
    );
    output.textures_delta.clear();
    crate::app::tests::support::painted_text(&output.shapes)
}

pub(super) fn flow_path(root: &Path, name: &str) -> PathBuf {
    files::path_of(root, name).unwrap()
}

fn ready<'a>(app: &'a mut App, path: &Path) -> &'a mut FlowEditor {
    match app.flows.editors.get_mut(path) {
        Some(Slot::Ready(editor)) => editor,
        _ => panic!("the editor is not ready"),
    }
}

/// Frames until the worker thread gave the flow, then a few more so the
/// graph has its sizes.
pub(super) fn settle(app: &mut App, ctx: &egui::Context, path: &Path) -> Painted {
    let started = Instant::now();
    while matches!(app.flows.editors.get(path), None | Some(Slot::Loading(_))) {
        assert!(started.elapsed() < Duration::from_secs(10), "worker thread");
        frame(app, ctx, path, Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..4 {
        frame(app, ctx, path, Vec::new());
    }
    frame(app, ctx, path, Vec::new())
}

/// Frames until the save of the editor ended.
fn saved(app: &mut App, ctx: &egui::Context, path: &Path) {
    let started = Instant::now();
    while ready(app, path).saving.is_some() {
        assert!(started.elapsed() < Duration::from_secs(10), "worker thread");
        frame(app, ctx, path, Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn click(
    app: &mut App,
    ctx: &egui::Context,
    path: &Path,
    (pos, button): (egui::Pos2, egui::PointerButton),
) {
    let event = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(app, ctx, path, vec![egui::Event::PointerMoved(pos)]);
    frame(app, ctx, path, vec![event(true)]);
    frame(app, ctx, path, vec![event(false)]);
}

pub(super) fn count(text: &Painted, label: &str) -> usize {
    text.iter().filter(|(_, line)| line == label).count()
}

/// The place of the `label` nearest to `to`, a few points inside it.
fn near(text: &Painted, label: &str, to: egui::Pos2) -> egui::Pos2 {
    let pos = text
        .iter()
        .filter(|(_, line)| line == label)
        .map(|(pos, _)| *pos)
        .min_by(|a, b| a.distance(to).total_cmp(&b.distance(to)))
        .unwrap_or_else(|| panic!("{label}: {text:?}"));
    egui::pos2(pos.x + 3.0, pos.y + 3.0)
}

fn at(text: &Painted, label: &str) -> egui::Pos2 {
    near(text, label, egui::Pos2::ZERO)
}

#[test]
fn graph_and_file_give_the_same_flow_both_ways() {
    let flow = flow::parse(FLOW).unwrap();
    let snarl = graph_of(&flow);
    let back = draft_of(&flow.name, &snarl).check().unwrap();
    assert_eq!(back.name, flow.name);
    for step in &flow.steps {
        let same = back.step(&step.id).unwrap();
        assert_eq!((&same.needs, &same.kind), (&step.needs, &step.kind));
    }
    // A saved place is kept; a step with none gets a column by its depth.
    assert_eq!(back.step("build").unwrap().at, Some([900, 40]));
    assert_eq!(back.step("plan").unwrap().at, Some([0, 0]));
    assert_eq!(back.step("approve").unwrap().at, Some([320, 0]));
    // The editor keeps the rules text of the file.
    let editor = FlowEditor::of_flow("/p".into(), "f", &flow, None);
    assert!(!editor.dirty());
    assert_eq!(editor.draft().check().unwrap(), {
        let mut same = flow.clone();
        for step in &mut same.steps {
            step.at = editor.draft().check().unwrap().step(&step.id).unwrap().at;
        }
        same
    });
}

#[test]
fn new_flow_starts_as_a_correct_flow_of_plan_gate_and_build() {
    let flow = draft_of("feature", &starter()).check().unwrap();
    let ids: Vec<_> = flow.steps.iter().map(|step| step.id.as_str()).collect();
    assert_eq!(ids, ["plan", "approve", "build"]);
    assert_eq!(flow.step("approve").unwrap().needs, ["plan"]);
    assert_eq!(flow.step("build").unwrap().needs, ["approve"]);
    assert!(matches!(
        flow.step("approve").unwrap().kind,
        StepKind::Gate { .. }
    ));
}

#[test]
fn wires_are_needs_and_empty_optional_fields_stay_out_of_the_file() {
    let mut snarl = Snarl::new();
    let a = snarl.insert_node(egui::Pos2::ZERO, Node::step(" one ", " claude ", "  "));
    let b = snarl.insert_node(egui::pos2(300.0, 0.0), Node::gate("ok", "Good?"));
    let c = snarl.insert_node(egui::pos2(600.0, 0.0), Node::step("two", "codex", "Go."));
    snarl.connect(output(a), input(b));
    snarl.connect(output(a), input(c));
    snarl.connect(output(b), input(c));
    let draft = draft_of("n", &snarl);
    assert_eq!(draft.steps[0].id, "one");
    assert_eq!(draft.steps[0].command.as_deref(), Some("claude"));
    assert_eq!(draft.steps[0].prompt, None);
    assert_eq!(draft.steps[0].cwd, None);
    assert_eq!(draft.steps[2].needs, ["ok", "one"]);
    let text = draft.to_toml().unwrap();
    for absent in ["cwd", "worktree", "rules"] {
        assert!(!text.contains(absent), "{absent}: {text}");
    }
    // A removed wire is a removed need.
    snarl.disconnect(output(a), input(c));
    assert_eq!(draft_of("n", &snarl).steps[2].needs, ["ok"]);
}

#[test]
fn new_node_ids_do_not_repeat() {
    let mut snarl = starter();
    assert_eq!(free_id(&snarl, "step"), "step");
    snarl.insert_node(egui::Pos2::ZERO, Node::step("step", "claude", ""));
    assert_eq!(free_id(&snarl, "step"), "step-2");
    snarl.insert_node(egui::Pos2::ZERO, Node::step("step-2", "claude", ""));
    assert_eq!(free_id(&snarl, "step"), "step-3");
    assert_eq!(free_id(&snarl, "plan"), "plan-2");
}

#[test]
fn plan_text_lists_the_steps_in_run_order_with_the_rules() {
    let flow = flow::parse(FLOW).unwrap();
    let mut draft = Draft::from(&flow);
    draft.steps.reverse();
    let plan = plan_text(&draft, "feature");
    let order: Vec<usize> = [
        "# Plan and build",
        "Obey AGENTS.md.",
        "## 1. plan (step)",
        "## 2. approve (gate)",
        "## 3. build (step)",
    ]
    .iter()
    .map(|part| plan.find(part).unwrap_or_else(|| panic!("{part}: {plan}")))
    .collect();
    assert!(order.is_sorted(), "{plan}");
    // The flow file's place and the order as a Mermaid flowchart: a box
    // is a step, a diamond is a gate.
    for part in [
        "Flow file: `.terminator/flows/feature.toml`",
        "```mermaid\nflowchart LR\n",
        "    n0[\"plan\"]\n    n1{\"approve\"}\n    n2[\"build\"]\n",
        "    n0 --> n1\n    n1 --> n2\n```",
        "## Rules\n",
        "- After: approve",
        "- Command: `claude`",
        "- You approve: Is the plan correct?",
        "- Folder: crates/app",
        "Write the plan.",
    ] {
        assert!(plan.contains(part), "{part}: {plan}");
    }
}

#[test]
fn flow_tab_opens_only_for_a_flow_name() {
    let project = project_with_flows();
    let (mut app, received, _data) = app_with_project(project.path());
    assert!(!app.open_flow_tab("p", project.path(), "bad name"));
    assert!(!app.open_flow_tab("other", project.path(), "feature"));
    assert!(app.open_flow_tab("p", project.path(), "feature"));
    // No editor, no file and no terminal before the tab paints.
    assert_eq!(app.flows.editors.len(), 0);
    assert!(!flow_path(project.path(), "feature").exists());
    assert!(received.try_recv().is_err());
}

#[test]
fn new_flow_writes_nothing_until_save_and_never_replaces_a_file() {
    let project = project_with_flows();
    let (mut app, received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "feature");
    settle(&mut app, &ctx, &path);
    assert!(!path.exists(), "nothing is written before Save");
    assert!(ready(&mut app, &path).dirty());

    ready(&mut app, &path).rules = " Obey AGENTS.md. ".into();
    ready(&mut app, &path).save();
    saved(&mut app, &ctx, &path);
    let editor = ready(&mut app, &path);
    assert_eq!(editor.error, None);
    assert!(!editor.dirty());
    let flow = flow::files::load(project.path(), "feature").unwrap();
    assert_eq!(flow.steps.len(), 3);
    assert_eq!(flow.rules.as_deref(), Some("Obey AGENTS.md."));

    // A new flow with the name of a flow that is there: Save refuses.
    let build = project.path().join(FLOW_DIR).join("build.toml");
    let before = std::fs::read_to_string(&build).unwrap();
    let editor = FlowEditor::new(project.path().into(), "build");
    app.flows
        .editors
        .insert(build.clone(), Slot::Ready(Box::new(editor)));
    ready(&mut app, &build).save();
    saved(&mut app, &ctx, &build);
    assert!(ready(&mut app, &build).error.is_some());
    assert_eq!(std::fs::read_to_string(&build).unwrap(), before);
    // The editor makes no terminal and types nothing.
    assert!(received.try_recv().is_err());
    assert_eq!(app.post_create.by_tab.len(), 0);
}

#[test]
fn save_of_a_wrong_graph_shows_the_error_and_writes_nothing() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    settle(&mut app, &ctx, &path);
    let before = std::fs::read_to_string(&path).unwrap();
    let editor = ready(&mut app, &path);
    assert!(!editor.dirty(), "an opened flow has no changes");
    // Two steps with one ID.
    editor
        .snarl
        .insert_node(egui::Pos2::ZERO, Node::step("one", "claude", ""));
    assert!(editor.dirty());
    editor.save();
    assert!(editor.saving.is_none(), "a wrong flow starts no write");
    assert!(editor.error.as_deref().unwrap().contains("used twice"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn machine_belongs_to_one_node_and_never_goes_into_the_draft() {
    let project = project_with_flows();
    let (mut app, _, _) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    settle(&mut app, &ctx, &path);
    let tab = Tab::Document {
        path: path.clone(),
        kind: DocumentKind::Flow,
    };
    app.insert("p", tab, None);
    let editor = ready(&mut app, &path);
    let one = editor
        .snarl
        .node_ids()
        .find(|(_, n)| n.id() == "one")
        .unwrap()
        .0;
    let Node::Step { machine, .. } = editor.snarl.get_node_mut(one).unwrap() else {
        panic!()
    };
    *machine = Some(Box::new(terminator_core::remote::agent::Target {
        session: "s1".into(),
        host: "server".into(),
        folder: "/work".into(),
        provider: terminator_core::remote::agent::Provider::Claude,
        model: None,
        transport: Default::default(),
        challenge: "challenge".into(),
        head: "base".into(),
        thread: "conversation".into(),
    }));
    editor.sync_history();
    assert!(!editor.dirty());
    assert_eq!(editor.draft(), editor.saved);
    app.flows.begin_frame();
    app.flow_editors_end_frame();
    let editor = ready(&mut app, &path);
    assert_eq!(editor.machines().next().unwrap().0, "one");
    *editor.snarl.get_node_mut(one).unwrap().id_mut() = "new".into();
    editor.sync_history();
    assert_eq!(editor.machines().next().unwrap().0, "new");
    assert!(editor.undo());
    assert_eq!(editor.machines().next().unwrap().0, "one");
    assert!(editor.redo());
    assert_eq!(editor.machines().next().unwrap().0, "new");
    let node = editor
        .snarl
        .node_ids()
        .find(|(_, n)| n.id() == "new")
        .unwrap()
        .0;
    canvas::duplicate(&mut editor.snarl, node).unwrap();
    assert_eq!(editor.machines().count(), 1);
    editor.snarl.remove_node(node);
    editor
        .snarl
        .insert_node(egui::Pos2::ZERO, Node::step("new", "claude", "next"));
    editor.sync_history();
    assert_eq!(editor.machines().count(), 0);
    assert!(editor.undo());
    assert_eq!(editor.machines().next().unwrap().0, "new");
    assert!(editor.undo());
    assert!(!editor.dirty());
    app.layouts.clear();
    app.flow_editors_end_frame();
    assert!(!app.flows.editors.contains_key(&path));
}

#[test]
fn closed_tab_keeps_a_flow_with_changes_and_drops_a_clean_one() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let (clean, changed) = (
        flow_path(project.path(), "build"),
        flow_path(project.path(), "feature"),
    );
    settle(&mut app, &ctx, &clean);
    settle(&mut app, &ctx, &changed);
    // A frame in which no pane paints an editor: the tabs are closed.
    app.flows.begin_frame();
    app.info = None;
    app.flow_editors_end_frame();
    assert!(!app.flows.editors.contains_key(&clean));
    assert!(ready(&mut app, &changed).dirty());
    assert!(
        app.info.as_deref().unwrap().contains("not saved"),
        "{:?}",
        app.info
    );
    // The same flow opens again with its changes.
    ready(&mut app, &changed).title = "Renamed".into();
    let text = settle(&mut app, &ctx, &changed);
    assert_eq!(count(&text, "Renamed"), 1, "{text:?}");
}

#[test]
fn wrong_flow_file_shows_its_error_and_open_as_text() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "broken");
    let text = settle(&mut app, &ctx, &path);
    assert!(matches!(
        app.flows.editors.get(&path),
        Some(Slot::Failed(_))
    ));
    for label in ["Open as text", "Read again"] {
        assert_eq!(count(&text, label), 1, "{label}: {text:?}");
    }
}

#[test]
fn editor_tab_shows_the_toolbar_the_steps_and_the_gate() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "feature");
    let text = settle(&mut app, &ctx, &path);
    for label in [
        "feature",
        "Step",
        "Gate",
        "Save",
        "Rules",
        "Preview",
        "Export",
        "Run",
        "New flow, not saved",
        "Flow rules",
        "plan",
        "approve",
        "build",
        "claude",
        "Write the plan in PLAN.md.",
        "Is the plan correct?",
    ] {
        assert!(count(&text, label) > 0, "{label}: {text:?}");
    }
    // No menu, no dialog and no form on a card before a click.
    for label in [
        "New step here",
        "Duplicate",
        "Remove",
        "Flow plan",
        "Runs after",
    ] {
        assert_eq!(count(&text, label), 0, "{label}: {text:?}");
    }
}

#[test]
fn new_flow_nodes_show_in_one_row_from_left_to_right() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "feature");
    let text = settle(&mut app, &ctx, &path);
    let (plan, approve, build) = (at(&text, "plan"), at(&text, "approve"), at(&text, "build"));
    assert!(
        (plan.y - approve.y).abs() < 1.0 && (approve.y - build.y).abs() < 1.0,
        "one row: {plan:?} {approve:?} {build:?}"
    );
    let (first, second) = (approve.x - plan.x, build.x - approve.x);
    assert!(
        first > 100.0 && (first - second).abs() < 8.0,
        "equal column steps: {plan:?} {approve:?} {build:?}"
    );
    // The first view shows all nodes: the last one is not cut off.
    assert!(plan.x > 0.0 && build.x < 1300.0, "{plan:?} {build:?}");
}

#[test]
fn right_click_shows_the_canvas_menu_and_the_card_menu() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "feature");
    let text = settle(&mut app, &ctx, &path);
    assert_eq!(count(&text, "Add step"), 0);
    let secondary = egui::PointerButton::Secondary;

    // Empty canvas above the cards.
    let empty = at(&text, "approve") - egui::vec2(0.0, 200.0);
    click(&mut app, &ctx, &path, (empty, secondary));
    let text = frame(&mut app, &ctx, &path, Vec::new());
    for label in ["Add step", "Add gate", "Fit to view", "Tidy layout"] {
        assert_eq!(count(&text, label), 1, "{label}: {text:?}");
    }
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, &ctx, &path, vec![escape]);

    // The ID label of a card.
    click(&mut app, &ctx, &path, (at(&text, "approve"), secondary));
    let text = frame(&mut app, &ctx, &path, Vec::new());
    for label in ["Edit…", "Duplicate", "Remove wires", "Remove"] {
        assert_eq!(count(&text, label), 1, "{label}: {text:?}");
    }
}

#[test]
fn banner_says_starting_after_run_and_an_ended_run_banner_can_be_hidden() {
    use terminator_core::flow::RunState;
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    settle(&mut app, &ctx, &path);
    let flow = flow::files::load(project.path(), "build").unwrap();
    let run = |name: &str, ended: bool| {
        let mut state = RunState::new(&flow, "build", "p");
        state.ended = ended;
        crate::flows::Run {
            dir: project.path().join(name),
            state,
            gone: false,
        }
    };
    let show = |app: &mut App, runs: Vec<crate::flows::Run>| {
        app.flows.set_runs(runs);
        settle(app, &ctx, &path)
    };

    // After a Run click, an older run of the flow is not shown as the news.
    let loaded = crate::flows::load_flows("p".into(), project.path().into());
    assert!(app.run_flow(&loaded, "build"));
    assert!(!app.run_flow(&loaded, "build"));
    let id = app.flows.launched[0].run.clone();
    let text = show(&mut app, vec![run("Build-100", true)]);
    assert_eq!(count(&text, "Starting the run…"), 1, "{text:?}");
    assert_eq!(count(&text, "Stopped"), 0, "{text:?}");

    // Only the exact run of this click ends the pending state.
    let text = show(&mut app, vec![run(&id, false)]);
    assert_eq!(count(&text, "Starting the run…"), 0, "{text:?}");
    assert_eq!(count(&text, "Running"), 1, "{text:?}");
    assert_eq!(app.flows.starting.len(), 0);

    // An ended run's banner goes away when the user closes it; a newer run
    // has its own banner.
    let text = show(&mut app, vec![run("Build-100", true)]);
    assert_eq!(count(&text, "Stopped"), 1, "{text:?}");
    app.flows
        .banner_hidden
        .insert(project.path().join("Build-100"));
    let text = show(&mut app, vec![run("Build-100", true)]);
    assert_eq!(count(&text, "Stopped"), 0, "{text:?}");
    let text = show(
        &mut app,
        vec![run("Build-200", true), run("Build-100", true)],
    );
    assert_eq!(count(&text, "Stopped"), 1, "{text:?}");
}

#[test]
fn unknown_remote_step_keeps_cancel_and_has_no_gate_actions() {
    use terminator_core::flow::{RunState, StepStatus};
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    let flow = flow::files::load(project.path(), "build").unwrap();
    let mut state = RunState::new(&flow, "build", "p");
    let step = state.steps.get_mut("one").unwrap();
    step.status = StepStatus::Running;
    step.remote = Some(flow::machines::Turn {
        id: terminator_core::id(),
        unknown: true,
        last_report: None,
        result: None,
        target: terminator_core::remote::agent::Target {
            session: "s1".into(),
            host: "server".into(),
            folder: "/work".into(),
            provider: Default::default(),
            model: None,
            transport: Default::default(),
            challenge: "challenge".into(),
            head: "base".into(),
            thread: "conversation".into(),
        },
    });
    assert!(!crate::flows::status::waits_for_user(step));
    app.flows.set_runs(vec![crate::flows::Run {
        dir: project.path().join("run"),
        state,
        gone: false,
    }]);
    let text = settle(&mut app, &ctx, &path);
    assert_eq!(count(&text, "Cancel run…"), 1, "{text:?}");
    for label in ["Approve", "Reject"] {
        assert_eq!(count(&text, label), 0, "{text:?}");
    }
}

#[test]
fn cards_show_the_newest_run_with_approve_on_a_gate_that_waits() {
    use terminator_core::flow::{RunState, StepStatus};
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    let text = settle(&mut app, &ctx, &path);
    assert_eq!(count(&text, "Approve"), 0, "no run: {text:?}");

    let flow = flow::files::load(project.path(), "build").unwrap();
    let mut state = RunState::new(&flow, "build", "p");
    state.steps.get_mut("one").unwrap().status = StepStatus::Done;
    state.steps.get_mut("one").unwrap().session = Some("s1".into());
    state.steps.get_mut("one").unwrap().note = Some("Fixed the test.".into());
    state.steps.get_mut("ok").unwrap().status = StepStatus::Running;
    app.flows.set_runs(vec![crate::flows::Run {
        dir: project.path().join("run"),
        state,
        gone: false,
    }]);
    let text = settle(&mut app, &ctx, &path);
    for label in [
        "done",
        "Fixed the test.",
        "Open terminal",
        "waits",
        "Saved",
        // The strip says the run waits: the shared run word of a gate.
        "Waits",
        "1 of 2 done",
        "ok: Good?",
    ] {
        assert_eq!(count(&text, label), 1, "{label}: {text:?}");
    }
    // Approve and Reject on the gate's card and in the run strip.
    for label in ["Approve", "Reject"] {
        assert_eq!(count(&text, label), 2, "{label}: {text:?}");
    }
}

#[test]
fn cards_show_only_the_runs_of_their_own_flow_file() {
    use terminator_core::flow::{RunState, StepStatus};
    let project = project_with_flows();
    // A second file with the same display name, "Build".
    let path = flow_path(project.path(), "build");
    std::fs::copy(&path, flow_path(project.path(), "copy")).unwrap();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    settle(&mut app, &ctx, &path);
    let flow = flow::files::load(project.path(), "build").unwrap();
    let run = |file: &str, gone: bool| {
        let mut state = RunState::new(&flow, file, "p");
        state.set("one", StepStatus::Done);
        state.set("ok", StepStatus::Running);
        if gone {
            state.cancel();
        }
        crate::flows::Run {
            dir: project.path().join(format!("{file}-1")),
            state,
            gone,
        }
    };
    let show = |app: &mut App, runs: Vec<crate::flows::Run>| {
        app.flows.set_runs(runs);
        settle(app, &ctx, &path)
    };

    // The run of the other file with the same name is not this flow's run.
    let text = show(&mut app, vec![run("copy", false)]);
    assert_eq!(count(&text, "Approve"), 0, "{text:?}");
    assert_eq!(count(&text, "Waits"), 0, "{text:?}");
    let text = show(&mut app, vec![run("copy", false), run("build", false)]);
    assert_eq!(count(&text, "Approve"), 2, "card and strip: {text:?}");
    assert_eq!(count(&text, "Waits"), 1, "{text:?}");

    // A run whose runner is gone is stopped: no Approve, and Run applies.
    let text = show(&mut app, vec![run("build", true)]);
    assert_eq!(count(&text, "Approve"), 0, "{text:?}");
    assert_eq!(count(&text, "Runner gone"), 1, "{text:?}");
}

#[test]
fn run_starts_the_runner_in_the_background_with_no_terminal() {
    use crate::app::tests::support::drain_updates;
    let project = project_with_flows();
    let (mut app, received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    app.answer_task_trust(project.path(), true);
    let loaded = crate::flows::load_flows("p".into(), project.path().into());
    assert!(app.run_flow(&loaded, "build"));
    assert!(
        !received
            .try_iter()
            .any(|job| matches!(job, Job::Control(_, After::Workspace(..)))),
        "no terminal for the runner"
    );
    assert!(app.post_create.by_tab.is_empty(), "nothing is typed");
    assert_eq!(app.flows.launched.len(), 1, "one runner process");
    drain_updates(&mut app, &ctx);
    let run = &app.flows.launched[0].run;
    assert!(app.open_tabs().any(
        |(_, tab)| matches!(tab,Tab::Document {kind:DocumentKind::Run,path} if path.ends_with(run))
    ));
}

#[test]
fn export_writes_the_plan_beside_the_flow_file() {
    let project = project_with_flows();
    let mut editor = FlowEditor::new(project.path().into(), "feature");
    editor.export_plan();
    let started = Instant::now();
    let plan = loop {
        assert!(started.elapsed() < Duration::from_secs(10), "worker thread");
        if let Some(plan) = editor.poll_export() {
            break plan;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(plan, project.path().join(FLOW_DIR).join("feature.md"));
    let text = std::fs::read_to_string(plan).unwrap();
    assert!(text.contains("## 2. approve (gate)"), "{text}");
    // The export makes no flow file.
    assert!(!flow_path(project.path(), "feature").exists());
}

/// Moves the first card of the editor of `path` by `by`.
fn move_card(app: &mut App, path: &Path, by: egui::Vec2) {
    let editor = ready(app, path);
    let node = editor.snarl.node_ids().next().unwrap().0;
    let card = editor.snarl.get_node_info_mut(node).unwrap();
    card.pos = egui::pos2(card.pos.x + by.x, card.pos.y + by.y);
}

/// Clicks the toolbar's Run. Gives the status note of the click: the
/// project is not trusted, so a Run that is on only says so.
fn click_run(app: &mut App, ctx: &egui::Context, path: &Path) -> Option<String> {
    let text = frame(app, ctx, path, Vec::new());
    app.info = None;
    click(
        app,
        ctx,
        path,
        (at(&text, "Run"), egui::PointerButton::Primary),
    );
    app.info.take()
}

#[test]
fn moved_card_is_a_layout_change_that_keeps_run_on() {
    let project = project_with_flows();
    let (mut app, received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    settle(&mut app, &ctx, &path);
    move_card(&mut app, &path, egui::vec2(120.0, 40.0));
    let editor = ready(&mut app, &path);
    assert!(editor.dirty(), "Save is on for the new place");
    assert!(!editor.changed(), "a place is display only");
    let text = frame(&mut app, &ctx, &path, Vec::new());
    assert_eq!(count(&text, "Layout not saved"), 1, "{text:?}");
    assert_eq!(click_run(&mut app, &ctx, &path), None, "Run is on");
    assert!(app.flows.inputs_form_open(), "Run opens the run form");
    app.flows.inputs_form = None;

    // A content change turns Run off until Save.
    ready(&mut app, &path).title = "Build 2".into();
    let text = frame(&mut app, &ctx, &path, Vec::new());
    assert_eq!(count(&text, "Changes not saved"), 1, "{text:?}");
    assert_eq!(click_run(&mut app, &ctx, &path), None, "Run is off");
    assert!(!app.flows.inputs_form_open(), "Run is off: nothing started");

    // Save of a moved card writes its place; the flow is saved again.
    ready(&mut app, &path).title = "Build".into();
    ready(&mut app, &path).save();
    saved(&mut app, &ctx, &path);
    assert!(!ready(&mut app, &path).dirty());
    let flow = flow::files::load(project.path(), "build").unwrap();
    assert!(flow.steps.iter().any(|step| step.at.is_some()));
    assert!(received.try_recv().is_err(), "nothing starts by itself");
}

#[test]
fn run_from_the_flows_window_waits_for_unsaved_editor_content() {
    use crate::app::tests::support::drain_updates;
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    app.answer_task_trust(project.path(), true);
    let loaded = crate::flows::load_flows("p".into(), project.path().into());
    settle(&mut app, &ctx, &path);

    // Content that is not saved: no terminal, the editor's tab and a note.
    ready(&mut app, &path).title = "Build 2".into();
    assert!(!app.run_flow(&loaded, "build"));
    assert!(app.flows.launched.is_empty(), "the run does not start");
    assert_eq!(app.post_create.by_tab.len(), 0);
    assert_eq!(app.flows.starting.len(), 0);
    assert_eq!(
        app.info.as_deref(),
        Some("The flow build has changes that are not saved. Save it, then run.")
    );
    drain_updates(&mut app, &ctx);
    let tab = app.layouts.get("p").map(|dock| dock.active.clone());
    assert!(tab.is_some(), "the editor's tab shows");

    // A moved card alone does not stop the run.
    ready(&mut app, &path).title = "Build".into();
    move_card(&mut app, &path, egui::vec2(60.0, 0.0));
    assert!(app.run_flow(&loaded, "build"));
    assert_eq!(app.flows.launched.len(), 1, "the runner starts");
}

#[test]
fn quit_does_not_ask_about_a_moved_card() {
    let project = project_with_flows();
    let (mut app, _received, _data) = app_with_project(project.path());
    let ctx = egui::Context::default();
    let path = flow_path(project.path(), "build");
    settle(&mut app, &ctx, &path);
    move_card(&mut app, &path, egui::vec2(60.0, 0.0));
    assert_eq!(app.unsaved_flows().len(), 0);
    app.accept_app_quit(&ctx);
    assert!(app.exit.active(), "a card's place is display only");
}

#[test]
fn editor_keeps_inputs_and_save_refuses_a_name_used_two_times() {
    let text = "version = 1\nname = \"Fix\"\n[inputs.issue]\ndescription = \"Issue\"\n[inputs.branch]\ndefault = \"\"\n[[step]]\nid = \"s\"\ncommand = \"echo {{inputs.issue}} {{inputs.branch}}\"\n";
    let flow = flow::parse(text).unwrap();
    let mut editor = FlowEditor::of_flow("/p".into(), "fix", &flow, None);
    assert!(!editor.dirty(), "the inputs round trip");
    assert_eq!(editor.draft().inputs, flow.inputs);
    let branch = editor
        .inputs
        .iter()
        .find(|row| row.name == "branch")
        .unwrap();
    assert!(!branch.required, "an empty default is a default");
    // A placeholder of a removed input is a check error on its command.
    editor.inputs.retain(|row| row.name != "issue");
    let error = inspector::check_error(&editor.draft()).expect("an error");
    assert_eq!(
        (error.step.as_deref(), error.field),
        (Some("s"), inspector::Field::Command)
    );
    editor.inputs = inputs::rows_of(&flow.inputs);
    editor.inputs.push(editor.inputs[0].clone());
    editor.save();
    assert!(editor.saving.is_none(), "nothing is written");
    assert!(
        editor
            .error
            .as_deref()
            .is_some_and(|e| e.contains("two times")),
        "{:?}",
        editor.error
    );
}

#[test]
fn editor_preserves_objectives_across_round_trip() {
    let text = r#"
version = 1
name = "Release"

[[step]]
id = "build"
command = "claude"

[[objectives]]
label = "Tests pass"
command = "cargo test"

[[objectives]]
label = "Manual sign-off"
manual = true
"#;
    let flow = flow::parse(text).unwrap();
    assert_eq!(flow.objectives.len(), 2);
    let editor = FlowEditor::of_flow("/p".into(), "release", &flow, None);
    assert!(!editor.dirty());
    let toml = editor.draft().to_toml().unwrap();
    let reparsed = flow::parse(&toml).unwrap();
    assert_eq!(reparsed.objectives, flow.objectives);
}
