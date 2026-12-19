use eframe::egui::{self};
use egui_dock::DockState;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};
use terminator_core::*;

use crate::*;
#[cfg(feature = "test-support")]
pub(crate) fn header_target(ctx: &egui::Context) -> impl Fn(&str) -> Option<egui::Rect> + '_ {
    |name| ctx.data(|data| data.get_temp(egui::Id::unique(("fixture-target", name))))
}

#[cfg(feature = "test-support")]
pub(crate) fn paint_header(app: &mut App, ctx: &egui::Context, events: &[egui::Event]) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 480.0),
            )),
            events: events.to_vec(),
            ..Default::default()
        },
        |ui| {
            let rect =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(ui.available_width(), 40.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                app.window_header(ui);
            });
        },
    );
    output.textures_delta.clear();
}

pub(crate) fn fixture() -> (App, egui::Context, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, Paths::at(dir.path().into()));
    // Classic dock is the baseline; IDE-mode tests opt in explicitly.
    app.preferences.ide_mode = false;
    app.preferences_writable = false;
    let state = State {
        projects: ["a", "b"]
            .into_iter()
            .map(|id| Project {
                id: id.into(),
                name: id.into(),
                path: PathBuf::from(format!("/{id}")),
                layout: serde_json::Value::Null,
            })
            .collect(),
        selected_project: Some("a".into()),
        ..Default::default()
    };
    app.apply_state(state);
    (app, ctx, dir)
}

pub(crate) fn session_fixture(sid: &str, kind: SessionKind) -> Session {
    Session {
        remote: None,
        review: false,
        id: sid.into(),
        project_id: "a".into(),
        label: sid.into(),
        cwd: "/a".into(),
        kind,
        file: None,
        lifecycle: Lifecycle::Running,
        created: 0,
        exit_code: None,
        rows: 24,
        cols: 80,
        generation: "fixture".into(),
        pid: Some(42),
        truncated: false,
        cwd_confirmed: true,
    }
}

pub(crate) fn poll_workspace_close_in_frame(app: &mut App, ctx: &egui::Context) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        },
        |ui| app.poll_workspace_close(ui.ctx()),
    );
    output.textures_delta.clear();
}

pub(crate) fn prompt_name(app: &App) -> Option<&str> {
    match &app.name_prompt {
        Some(
            workspace_ops::NamePrompt::File { name, .. }
            | workspace_ops::NamePrompt::Folder { name, .. }
            | workspace_ops::NamePrompt::Rename { name, .. },
        ) => Some(name),
        None => None,
    }
}

#[cfg(feature = "test-support")]
pub(crate) fn placeholder_center(
    shapes: &[egui::epaint::ClippedShape],
    needle: &str,
) -> Option<f32> {
    fn walk(shape: &egui::Shape, needle: &str) -> Option<f32> {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    if let Some(center) = walk(shape, needle) {
                        return Some(center);
                    }
                }
                None
            }
            egui::Shape::Text(text) if text.galley.text() == needle => {
                let bounds = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                Some(bounds.center().y)
            }
            _ => None,
        }
    }
    shapes
        .iter()
        .find_map(|clipped| walk(&clipped.shape, needle))
}

pub(crate) fn paint_explorer(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    let cwd = PathBuf::from("/a");
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 320.0),
            )),
            events,
            ..Default::default()
        },
        |ui| app.explorer_toolbar(ui, &cwd),
    );
    output.textures_delta.clear();
}

pub(crate) fn key_press(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(crate) fn assert_no_workspace_job(requests: &Receiver<Job>) {
    while let Ok(job) = requests.try_recv() {
        assert!(
            !matches!(job, Job::Workspace(..)),
            "explorer prompt must not submit"
        );
    }
}

pub(crate) fn assert_rename_blocks(app: &App) {
    assert!(app.rename_session.is_some());
    assert!(!app.terminal_input_enabled("named"));
    assert!(!app.strip_terminal_input_enabled("named"));
    assert!(!app.shortcut_allowed(Action::NewTerminal));
    assert!(app.browser_covered());
}

pub(crate) fn assert_rename_draft_stays_live(app: &App) {
    assert_eq!(
        app.rename_session.as_ref().map(|(_, title)| title.as_str()),
        Some("Draft")
    );
    assert!(app.terminal_input_enabled("named"));
    assert!(app.strip_terminal_input_enabled("named"));
    assert!(app.shortcut_allowed(Action::NewTerminal));
    assert!(!app.browser_covered());
}

pub(crate) fn visible_ids(app: &App) -> Vec<String> {
    app.visible_projects()
        .into_iter()
        .map(|project| project.id.clone())
        .collect()
}

pub(crate) struct DrainUntilProjectActivityInput<'a> {
    pub(crate) app: &'a mut App,
    pub(crate) ctx: &'a egui::Context,
    pub(crate) project: &'a str,
    pub(crate) at_least: u64,
}

/// Pump `process_updates` until `project`'s activity stamp reaches
/// `at_least`. One pass drains at most 64 updates or 2 ms
/// (`ResultBudget`), so on a loaded machine a single pass may service
/// background completions first and leave the test's own update queued.
/// Production pumps every frame; tests must do the same.
pub(crate) fn drain_until_project_activity(input: DrainUntilProjectActivityInput<'_>) {
    let DrainUntilProjectActivityInput {
        app,
        ctx,
        project,
        at_least,
    } = input;
    for _ in 0..1_000 {
        app.process_updates(ctx);
        if app
            .preferences
            .project_activity
            .get(project)
            .is_some_and(|stamp| *stamp >= at_least)
        {
            return;
        }
    }
    panic!("timed out waiting for {project} activity to reach {at_least}");
}

/// One pass drains at most 64 updates or 2 ms, and startup completions
/// sit ahead of the test's own update. A loaded runner can defer that
/// update past a single call, so pump the way production pumps each frame.
pub(crate) fn pump_until(app: &mut App, ctx: &egui::Context, mut ready: impl FnMut(&App) -> bool) {
    for _ in 0..100 {
        app.process_updates(ctx);
        if ready(app) {
            return;
        }
    }
    panic!("timed out waiting for a queued update");
}

/// Wait for every already-queued local update to be handled, including updates
/// whose expected result is no state change. Keep the real per-frame budget.
pub(crate) fn drain_updates(app: &mut App, ctx: &egui::Context) {
    let (reply, completed) = mpsc::channel();
    app.update_tx.send(Update::TestBarrier(reply)).unwrap();
    pump_until(app, ctx, |_| completed.try_recv().is_ok());
}

#[test]
fn update_barrier_waits_across_frame_budget_boundaries() {
    let (mut app, ctx, _dir) = fixture();
    for index in 0..256 {
        app.update_tx
            .send(Update::Info(format!("queued-{index}")))
            .unwrap();
    }
    let (reply, completed) = mpsc::channel();
    app.update_tx.send(Update::TestBarrier(reply)).unwrap();
    app.process_updates(&ctx);
    assert!(matches!(
        completed.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    drain_updates(&mut app, &ctx);
    completed.try_recv().unwrap();
    assert_eq!(app.info.as_deref(), Some("queued-255"));
}

/// Drive one headless frame with the IDE strip painted before the main
/// dock, matching `App::ui`, so a release is seen by both drop targets.
#[cfg(feature = "test-support")]
pub(crate) fn cross_dock_frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            egui::Panel::bottom("ide-terminal")
                .resizable(false)
                .exact_size(180.0)
                .show(ui, |ui| app.ide_terminal_strip(ui));
            let mut dock = app.layouts.remove("a").unwrap_or_else(Workspace::empty);
            app.workspace_bar(ui, "a", &mut dock);
            app.paint_dock(ui, "a", &mut dock);
            app.layouts.insert("a".into(), dock);
            if app.pending_layout_save {
                app.pending_layout_save = false;
                app.note_focus_baselines();
            }
        },
    );
    output.textures_delta.clear();
}

#[cfg(feature = "test-support")]
pub(crate) struct CrossGlideInput<'a> {
    pub(crate) app: &'a mut App,
    pub(crate) ctx: &'a egui::Context,
    pub(crate) from: egui::Pos2,
    pub(crate) to: egui::Pos2,
    pub(crate) steps: usize,
}

#[cfg(feature = "test-support")]
pub(crate) fn cross_glide(input: CrossGlideInput<'_>) {
    let CrossGlideInput {
        app,
        ctx,
        from,
        to,
        steps,
    } = input;
    for step in 1..=steps {
        // Glide step is a UI coordinate blend; the count can exceed the f32 mantissa.
        let k = step as f32 / steps as f32;
        cross_dock_frame(
            app,
            ctx,
            vec![egui::Event::PointerMoved(egui::pos2(
                from.x + (to.x - from.x) * k,
                from.y + (to.y - from.y) * k,
            ))],
        );
    }
}

/// Drive one headless frame of the strip plus the dock in real panel
/// order (strip first, dock after) with synthetic pointer events.
/// Needs test-support for the geometry records.
#[cfg(feature = "test-support")]
pub(crate) fn combined_frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            let mut dock = app.layouts.remove("a").unwrap_or_else(Workspace::empty);
            app.workspace_bar(ui, "a", &mut dock);
            app.paint_dock(ui, "a", &mut dock);
            app.layouts.insert("a".into(), dock);
        },
    );
    output.textures_delta.clear();
}

#[cfg(feature = "test-support")]
pub(crate) fn frame_center(app: &App, ctx: &egui::Context, name: &str) -> egui::Pos2 {
    let rect = app
        .fixture_rect(ctx, name)
        .unwrap_or_else(|| panic!("missing geometry for {name}"));
    egui::pos2(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0)
}

#[cfg(feature = "test-support")]
pub(crate) fn frame_press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

#[cfg(feature = "test-support")]
pub(crate) struct FrameGlideInput<'a> {
    pub(crate) app: &'a mut App,
    pub(crate) ctx: &'a egui::Context,
    pub(crate) from: egui::Pos2,
    pub(crate) to: egui::Pos2,
    pub(crate) steps: usize,
}

#[cfg(feature = "test-support")]
pub(crate) fn frame_glide(input: FrameGlideInput<'_>) {
    let FrameGlideInput {
        app,
        ctx,
        from,
        to,
        steps,
    } = input;
    for step in 1..=steps {
        // Glide step is a UI coordinate blend; the count can exceed the f32 mantissa.
        let k = step as f32 / steps as f32;
        combined_frame(
            app,
            ctx,
            vec![egui::Event::PointerMoved(egui::pos2(
                from.x + (to.x - from.x) * k,
                from.y + (to.y - from.y) * k,
            ))],
        );
    }
}

pub(crate) struct NoticeFixtureInput<'a> {
    pub(crate) id: &'a str,
    pub(crate) session: &'a str,
    pub(crate) state: AgentState,
    pub(crate) created: u64,
}

pub(crate) fn notice_fixture(input: NoticeFixtureInput<'_>) -> Notification {
    let NoticeFixtureInput {
        id,
        session,
        state,
        created,
    } = input;
    Notification {
        id: id.into(),
        session_id: session.into(),
        invocation_id: id.into(),
        request_id: None,
        state,
        summary: state.label().into(),
        details: "Agent: codex\nEvent: PermissionRequest\nSession: test".into(),
        created,
        read: false,
        dismissed: false,
        resolved: false,
        snoozed_until: 0,
        prompt_key: None,
        turn_id: None,
        passive: false,
        uncertain: false,
    }
}

#[cfg(feature = "test-support")]
pub(crate) fn agent_target(ctx: &egui::Context, name: &str) -> Option<egui::Rect> {
    ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(("fixture-target", name))))
}

#[cfg(feature = "test-support")]
pub(crate) fn render_agents(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 800.0),
            )),
            events,
            ..Default::default()
        },
        |ui| app.agents_view(ui),
    );
    output.textures_delta.clear();
}

pub(crate) struct GenerationHealthInput<'a> {
    pub(crate) id: &'a str,
    pub(crate) directory: &'a std::path::Path,
    pub(crate) revision: u64,
    pub(crate) status: generations::Status,
}

pub(crate) fn generation_health(input: GenerationHealthInput<'_>) -> generations::Health {
    let GenerationHealthInput {
        id,
        directory,
        revision,
        status,
    } = input;
    generations::Health {
        owner: generations::Generation {
            id: id.into(),
            data: directory.to_path_buf(),
            runtime: directory.to_path_buf(),
            version: "0.35.0".into(),
            build: "fixture".into(),
            protocol: 1,
            catalog: 1,
            status,
            pid: None,
        },
        revision,
        error: None,
        live_sessions: 1,
        capabilities: Vec::new(),
        helper: None,
    }
}

#[cfg(feature = "test-support")]
pub(crate) fn click_agent_target(app: &mut App, ctx: &egui::Context, name: &str) {
    render_agents(app, ctx, vec![]);
    let pos = agent_target(ctx, name).unwrap().center();
    render_agents(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    render_agents(
        app,
        ctx,
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        }],
    );
    render_agents(
        app,
        ctx,
        vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        }],
    );
}

#[cfg(feature = "test-support")]
pub(crate) fn waiting_inbox() -> (App, egui::Context, tempfile::TempDir, mpsc::Receiver<Job>) {
    let (mut app, ctx, dir) = fixture();
    app.state.sessions = vec![session_fixture("live-shell", SessionKind::Shell)];
    app.state.notifications = vec![notice_fixture(NoticeFixtureInput {
        id: "wait",
        session: "live-shell",
        state: AgentState::WaitingPermission,
        created: now(),
    })];
    let (jobs, received) = mpsc::channel();
    app.jobs = jobs.into();
    (app, ctx, dir, received)
}

#[cfg(feature = "test-support")]
pub(crate) fn control_actions(received: &mpsc::Receiver<Job>) -> Vec<String> {
    let mut actions = Vec::new();
    while let Ok(job) = received.try_recv() {
        if let Job::Control(request, _) = job {
            match *request {
                Request::Notice { action, .. } => actions.push(action),
                Request::Focus { .. } => actions.push("focus".into()),
                _ => {}
            }
        }
    }
    actions
}

pub(crate) struct FloatWindowInput<'a> {
    pub(crate) name: &'a str,
    pub(crate) project: &'a str,
    pub(crate) home: &'a str,
    pub(crate) tabs: Vec<Tab>,
}

pub(crate) fn float_window(input: FloatWindowInput<'_>) -> FloatingWindow {
    let FloatWindowInput {
        name,
        project,
        home,
        tabs,
    } = input;
    FloatingWindow {
        viewport: egui::ViewportId::from_hash_of(name),
        dock: Some(DockState::new(tabs)),
        home: (project.into(), home.into()),
    }
}

pub(crate) struct DockedIssuerInput<'a> {
    pub(crate) project: &'a str,
    pub(crate) tab: &'a str,
    pub(crate) node: Option<egui_dock::NodePath>,
    pub(crate) delayed: bool,
}

pub(crate) fn docked_issuer(
    input: DockedIssuerInput<'_>,
) -> Option<crate::native_editor::CloseIssuer> {
    let DockedIssuerInput {
        project,
        tab,
        node,
        delayed,
    } = input;
    Some(crate::native_editor::CloseIssuer::Docked {
        project: project.into(),
        tab: tab.into(),
        node,
        delayed,
    })
}

/// Every text run painted into `shapes`, in paint order, with its position.
pub(crate) fn painted_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<(egui::Pos2, String)> {
    fn walk(out: &mut Vec<(egui::Pos2, String)>, shape: &egui::Shape) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(out, shape);
                }
            }
            egui::Shape::Text(text) => out.push((text.pos, text.galley.text().to_owned())),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&mut out, &clipped.shape);
    }
    out
}

/// The rect of every texture (icon) painted into `shapes`, in paint order.
#[cfg(feature = "test-support")]
pub(crate) fn painted_icon_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::Rect> {
    fn walk(out: &mut Vec<egui::Rect>, shape: &egui::Shape) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(out, shape);
                }
            }
            egui::Shape::Rect(rect) if rect.brush.is_some() => out.push(rect.rect),
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                out.push(mesh.calc_bounds());
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&mut out, &clipped.shape);
    }
    out
}

/// The strings of [`painted_text`], without positions.
pub(crate) fn painted_strings(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    painted_text(shapes)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}
