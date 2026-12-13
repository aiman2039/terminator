use super::super::tests::{app_with_project, painted_frames, project_with_flows};
use super::*;
use terminator_core::flow::{RunState, files};

#[test]
fn run_tab_round_trips_without_launching_a_runner() {
    let project = project_with_flows();
    let (mut app, received, data) = app_with_project(project.path());
    let dir = data.path().join("flows/build-42");
    let tab = Tab::Document {
        path: dir.clone(),
        kind: DocumentKind::Run,
    };
    assert_eq!(tab.layout_version(), 16);
    let mut ws =
        crate::workspace::Workspace::from_layout(egui_dock::DockState::new(vec![tab.clone()]));
    ws.version = tab.layout_version();
    let restored = crate::workspace::Workspace::load(serde_json::to_value(ws).unwrap()).unwrap();
    assert!(restored.tabs[0].layout.find_tab(&tab).is_some());
    let flow = files::load(project.path(), "build").unwrap();
    let mut state = RunState::new(&flow, "build", "p");
    state.set("one", StepStatus::Done);
    state.steps.get_mut("one").unwrap().note = Some("Review the actual plan".into());
    state.set("ok", StepStatus::Running);
    let run = Run {
        state,
        dir: dir.clone(),
        gone: false,
    };
    assert_eq!(current_step(&run), Some("ok"));
    app.flows.set_runs(vec![run]);
    let ctx = egui::Context::default();
    let text = painted_frames(&ctx, |ui| app.flow_run_view(ui, &dir));
    assert!(text.iter().any(|t| t == "Approve"), "{text:?}");
    assert!(text.join(" ").contains("actual plan"), "{text:?}");
    assert!(app.flows.launched.is_empty() && received.try_recv().is_err());
}

fn wide_view(app: &mut App, dir: &Path) -> String {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 900.0),
            )),
            ..Default::default()
        },
        |ui| app.flow_run_view(ui, dir),
    );
    output.textures_delta.clear();
    crate::app::tests::support::painted_strings(&output.shapes).join(" ")
}

#[test]
fn failed_step_explains_retry_only_while_the_runner_is_live() {
    let project = project_with_flows();
    let (mut app, received, data) = app_with_project(project.path());
    let dir = data.path().join("flows/build-88");
    let flow = files::load(project.path(), "build").unwrap();
    let mut state = RunState::new(&flow, "build", "p");
    state.fail("one", "Build failed");
    let step = state.steps.get_mut("one").unwrap();
    step.started = Some(7);
    step.finished = Some(74);
    assert_eq!(duration(step, 900), "01:07");
    let mut run = Run {
        state,
        dir: dir.clone(),
        gone: false,
    };
    assert_eq!(current_step(&run), Some("one"));
    app.flows.set_runs(vec![run.clone()]);
    let text = wide_view(&mut app, &dir);
    for expected in [
        "Waiting for retry",
        "Build failed",
        "Retry step",
        "01:07",
        "Run history",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    run.state.ended = true;
    app.flows.set_runs(vec![run]);
    let text = wide_view(&mut app, &dir);
    for expected in [
        "Results",
        "Export report",
        "Review working changes",
        "Run history",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert!(!text.contains("Retry step"));
    assert!(app.flows.launched.is_empty() && received.try_recv().is_err());
}
