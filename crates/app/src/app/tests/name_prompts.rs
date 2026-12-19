use super::*;

#[test]
fn explorer_prompts_do_not_suspend_terminal_input() {
    let (mut app, _, _dir) = fixture();
    app.open_name_prompt(workspace_ops::NamePrompt::File {
        dir: PathBuf::from("/a"),
        name: "a.txt".into(),
    });
    app.pending_delete = vec![PathBuf::from("/a/old")];
    assert!(app.terminal_input_enabled("shell"));
    assert!(app.strip_terminal_input_enabled("shell"));
    app.center = CenterPage::Settings;
    assert!(!app.terminal_input_enabled("shell"));
    assert!(app.strip_terminal_input_enabled("shell"));
    app.center = CenterPage::Workspace;
    app.state
        .sessions
        .push(session_fixture("shell", SessionKind::Shell));
    app.rename_session = Some(("shell".into(), "shell".into()));
    assert!(!app.terminal_input_enabled("shell"));
    assert!(!app.strip_terminal_input_enabled("shell"));
}

#[test]
fn hidden_rename_field_releases_terminal_input() {
    let (mut app, ctx, _dir) = fixture();
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    app.state.sessions = vec![session_fixture("named", SessionKind::Shell)];
    app.state.sessions = vec![session_fixture("named", SessionKind::Shell)];
    app.preferences.expanded.insert("a".into(), true);
    begin_draft_rename(&mut app, RenameSurface::Sidebar);
    sidebar_hiding_releases_rename(&mut app, &ctx);
    painted_rename_releases_focus_when_hidden(&mut app, &ctx);

    begin_draft_rename(&mut app, RenameSurface::Pane);
    covers_keep_the_pane_rename_draft(&mut app, &ctx);
    strip_input_follows_the_strip(&mut app);

    app.state.sessions = vec![ended_session_fixture()];
    app.state.agents = vec![stopped_agent_fixture()];
    app.preferences.tool = SidebarTool::History;
    app.preferences.visible = true;
    begin_draft_rename(&mut app, RenameSurface::Sidebar);
    history_hiding_releases_rename(&mut app);

    app.state.sessions = vec![session_fixture("named", SessionKind::Shell)];
    begin_draft_rename(&mut app, RenameSurface::Workspace);
    app.note_rename_frame(&ctx);
    assert_rename_blocks(&app);
    app.note_rename_frame(&ctx);
    assert_rename_draft_stays_live(&app);
    while requests.try_recv().is_ok() {}
    paint_workspace_rename(&mut app, &ctx);
    app.note_rename_frame(&ctx);
    assert_rename_blocks(&app);
    assert!(requests.try_recv().is_err());
}

/// Starts renaming `named` on `surface` with a typed "Draft" title.
fn begin_draft_rename(app: &mut App, surface: RenameSurface) {
    app.begin_rename("named", surface);
    app.rename_session.as_mut().unwrap().1 = "Draft".into();
    assert_rename_blocks(app);
}

/// `hide` takes the rename field off screen, keeping the draft but
/// releasing input; `show` brings it back and it blocks again.
fn assert_hiding_releases(app: &mut App, hide: fn(&mut App), show: fn(&mut App)) {
    hide(app);
    assert_rename_draft_stays_live(app);
    show(app);
    assert_rename_blocks(app);
}

fn sidebar_hiding_releases_rename(app: &mut App, ctx: &egui::Context) {
    app.preferences.left_visible = false;
    app.suspend_hidden_rename(ctx);
    assert_rename_draft_stays_live(app);
    app.preferences.left_visible = true;
    assert_rename_blocks(app);
    assert_hiding_releases(
        app,
        |app| app.preferences.set_left_content(LeftContent::Agents),
        |app| app.preferences.set_left_content(LeftContent::Projects),
    );
    assert_hiding_releases(
        app,
        |app| {
            app.preferences.expanded.insert("a".into(), false);
        },
        |app| {
            app.preferences.expanded.insert("a".into(), true);
        },
    );
    assert_hiding_releases(
        app,
        |app| {
            app.preferences.hidden_projects.insert("a".into());
        },
        |app| {
            app.preferences.hidden_projects.remove("a");
        },
    );
}

fn painted_rename_releases_focus_when_hidden(app: &mut App, ctx: &egui::Context) {
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.projects(ui));
    output.textures_delta.clear();
    assert!(app.rename_painted);
    assert!(ctx.memory(|memory| memory.focused().is_some()));
    app.preferences.left_visible = false;
    app.suspend_hidden_rename(ctx);
    assert!(ctx.memory(|memory| memory.focused().is_none()));
    assert_rename_draft_stays_live(app);
    app.preferences.left_visible = true;
}

fn covers_keep_the_pane_rename_draft(app: &mut App, ctx: &egui::Context) {
    // The Search popup floats over the panes, so it is not a cover.
    let covers: [fn(&mut App); 4] = [
        |app| app.center = CenterPage::Settings,
        |app| app.center = CenterPage::Player,
        |app| app.center = CenterPage::Worktrees,
        |app| app.center = CenterPage::Search("live".into()),
    ];
    for cover in covers {
        cover(app);
        app.suspend_hidden_rename(ctx);
        assert_eq!(
            app.rename_session.as_ref().map(|(_, title)| title.as_str()),
            Some("Draft")
        );
        assert!(app.strip_terminal_input_enabled("named"));
        app.center = CenterPage::Workspace;
        assert_rename_blocks(app);
    }
    app.worktree_draft = Some(worktree_ui::WorktreeDraft {
        source: "a".into(),
        start: "HEAD".into(),
        branch: "task".into(),
        dest: "/tmp/task".into(),
        open_terminal: true,
        ..Default::default()
    });
    app.center = CenterPage::WorktreeDraft;
    assert!(app.strip_terminal_input_enabled("named"));
    app.hide_center_overlay();
    assert_rename_blocks(app);
}

fn strip_input_follows_the_strip(app: &mut App) {
    app.preferences.ide_mode = true;
    app.preferences.ide_strip_docks.0.insert(
        "a".into(),
        egui_dock::DockState::new(vec![Tab::Terminal("named".into())]),
    );
    app.center = CenterPage::Settings;
    assert!(!app.strip_terminal_input_enabled("named"));
    app.preferences.ide_terminal_collapsed = true;
    assert!(app.strip_terminal_input_enabled("named"));
    app.center = CenterPage::Workspace;
    app.preferences.ide_mode = false;
    app.preferences.ide_terminal_collapsed = false;
    app.preferences.ide_strip_docks.0.clear();
}

fn ended_session_fixture() -> Session {
    let mut ended = session_fixture("named", SessionKind::Shell);
    ended.lifecycle = Lifecycle::Ended;
    ended
}

fn stopped_agent_fixture() -> Agent {
    Agent {
        invocation_id: "agent-1".into(),
        session_id: "named".into(),
        kind: "codex".into(),
        provider_session_id: Some("provider-1".into()),
        state: AgentState::Stopped,
        sequence: None,
        updated: 0,
        resume: Some(Resume {
            program: "codex".into(),
            args: vec!["resume".into(), "provider-1".into()],
        }),
        process: None,
        parent_invocation_id: None,
        name: None,
    }
}

fn history_hiding_releases_rename(app: &mut App) {
    assert_hiding_releases(
        app,
        |app| app.preferences.visible = false,
        |app| app.preferences.visible = true,
    );
    assert_hiding_releases(
        app,
        |app| app.preferences.tool = SidebarTool::Agents,
        |app| app.preferences.tool = SidebarTool::History,
    );
    assert_hiding_releases(
        app,
        |app| {
            app.preferences.history_expanded.insert("a".into(), false);
        },
        |app| {
            app.preferences.history_expanded.insert("a".into(), true);
        },
    );
    assert_hiding_releases(
        app,
        |app| app.preferences.history_filter = "zzz".into(),
        |app| app.preferences.history_filter.clear(),
    );
}

fn paint_workspace_rename(app: &mut App, ctx: &egui::Context) {
    let rect = egui::Rect::from_min_size(egui::pos2(8.0, 8.0), egui::vec2(220.0, 24.0));
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(260.0, 80.0),
            )),
            ..Default::default()
        },
        |ui| {
            app.inline_rename(crate::workspace_ui::InlineRenameInput {
                ui,
                sid: "named",
                surface: RenameSurface::Workspace,
                rect,
            })
        },
    );
    output.textures_delta.clear();
}

#[test]
fn name_prompt_takes_keys_until_a_terminal_press() {
    let (mut app, ctx, _dir) = fixture();
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    app.name_prompt = Some(workspace_ops::NamePrompt::File {
        dir: PathBuf::from("/a"),
        name: String::new(),
    });
    paint_explorer(&mut app, &ctx, vec![egui::Event::Text("nope".into())]);
    assert_eq!(prompt_name(&app), Some(""));
    assert_no_workspace_job(&requests);

    app.open_name_prompt(workspace_ops::NamePrompt::File {
        dir: PathBuf::from("/a"),
        name: String::new(),
    });
    paint_explorer(&mut app, &ctx, vec![]);
    assert_eq!(
        ctx.memory(eframe::egui::Memory::focused),
        app.name_prompt_widget
    );
    paint_explorer(&mut app, &ctx, vec![egui::Event::Text("a.txt".into())]);
    assert_eq!(prompt_name(&app), Some("a.txt"));
    assert_no_workspace_job(&requests);

    app.terminal_pressed(&ctx, "shell");
    assert_eq!(app.active_session.as_deref(), Some("shell"));
    assert_eq!(prompt_name(&app), Some("a.txt"));
    assert!(!app.name_prompt_focus);
    assert_ne!(
        ctx.memory(eframe::egui::Memory::focused),
        app.name_prompt_widget
    );
    paint_explorer(&mut app, &ctx, vec![egui::Event::Text("more".into())]);
    assert_eq!(prompt_name(&app), Some("a.txt"));
    assert_no_workspace_job(&requests);
}

#[test]
#[cfg(feature = "test-support")]
fn name_prompt_wraps_when_the_sidebar_narrows() {
    let (mut app, ctx, _dir) = fixture();
    let cwd = PathBuf::from("/a");
    let paint = |app: &mut App, width: f32, folder: bool| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 240.0),
                )),
                ..Default::default()
            },
            |ui| {
                let prompt = if folder {
                    workspace_ops::NamePrompt::Folder {
                        dir: cwd.clone(),
                        name: String::new(),
                    }
                } else {
                    workspace_ops::NamePrompt::File {
                        dir: cwd.clone(),
                        name: String::new(),
                    }
                };
                app.open_name_prompt(prompt);
                app.explorer_toolbar(ui, &cwd);
            },
        );
        output.textures_delta.clear();
    };
    let top = |app: &App, name: &str| {
        app.fixture_rect(&ctx, name)
            .unwrap_or_else(|| panic!("missing {name}"))[1]
    };
    paint(&mut app, 480.0, false);
    let field = top(&app, "explorer-name-field");
    let save = top(&app, "explorer-name-save");
    let cancel = top(&app, "explorer-name-cancel");
    assert!(
        (field - save).abs() < 2.0 && (field - cancel).abs() < 2.0,
        "wide sidebar keeps the name prompt on one row, field={field} save={save} cancel={cancel}"
    );
    paint(&mut app, 200.0, false);
    let field = top(&app, "explorer-name-field");
    let save = top(&app, "explorer-name-save");
    assert!(
        save > field + 8.0,
        "narrow sidebar wraps Save below the name field, field={field} save={save}"
    );

    paint(&mut app, 200.0, true);
    let field = top(&app, "explorer-name-field");
    let save = top(&app, "explorer-name-save");
    assert!(
        save > field + 8.0,
        "narrow sidebar wraps a new-folder prompt, field={field} save={save}"
    );
}

#[test]
#[cfg(feature = "test-support")]
fn singleline_placeholder_is_vertically_centered() {
    let (mut app, ctx, _dir) = fixture();
    let cwd = PathBuf::from("/a");
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360.0, 220.0),
            )),
            ..Default::default()
        },
        |ui| app.explorer_toolbar(ui, &cwd),
    );
    let field = app
        .fixture_rect(&ctx, "explorer-search")
        .expect("search field");
    let field_center = field[1] + field[3] / 2.0;
    let glyph =
        placeholder_center(&output.shapes, "Find in folder").expect("Find in folder placeholder");
    output.textures_delta.clear();
    assert!(
        (glyph - field_center).abs() < 2.0,
        "placeholder center {glyph} should match the field center {field_center}"
    );
}

#[test]
fn name_prompt_enter_submits_and_cancel_clears() {
    let (mut app, ctx, _dir) = fixture();
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    app.open_name_prompt(workspace_ops::NamePrompt::File {
        dir: PathBuf::from("/a"),
        name: String::new(),
    });
    paint_explorer(&mut app, &ctx, vec![]);
    paint_explorer(
        &mut app,
        &ctx,
        vec![
            egui::Event::Text("a.txt".into()),
            key_press(egui::Key::Enter),
        ],
    );
    assert!(app.name_prompt.is_none());
    let job = requests.try_recv().expect("enter submits the name");
    match job {
        Job::Workspace(root, workspace_ops::Op::CreateFile(path)) => {
            assert_eq!(root, PathBuf::from("/a"));
            assert_eq!(path, PathBuf::from("/a/a.txt"));
        }
        _ => panic!("enter did not queue a file create"),
    }

    app.open_name_prompt(workspace_ops::NamePrompt::Folder {
        dir: PathBuf::from("/a"),
        name: "dir".into(),
    });
    paint_explorer(&mut app, &ctx, vec![]);
    paint_explorer(&mut app, &ctx, vec![key_press(egui::Key::Tab)]);
    paint_explorer(&mut app, &ctx, vec![key_press(egui::Key::Tab)]);
    paint_explorer(&mut app, &ctx, vec![key_press(egui::Key::Space)]);
    assert!(app.name_prompt.is_none());
    assert_no_workspace_job(&requests);
}

#[test]
fn hidden_sidebar_keeps_explorer_prompts() {
    let (mut app, ctx, _dir) = fixture();
    app.name_prompt = Some(workspace_ops::NamePrompt::Rename {
        from: PathBuf::from("/a/old"),
        name: "kept".into(),
        dir: false,
    });
    app.pending_delete = vec![PathBuf::from("/a/old")];
    for tool in [
        SidebarTool::Agents,
        SidebarTool::History,
        SidebarTool::Info,
        SidebarTool::Git,
    ] {
        app.preferences.tool = tool;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(360.0, 480.0),
                )),
                ..Default::default()
            },
            |ui| app.sidebar(ui),
        );
        output.textures_delta.clear();
        assert_eq!(prompt_name(&app), Some("kept"));
        assert_eq!(app.pending_delete, [PathBuf::from("/a/old")]);
        assert!(app.terminal_input_enabled("shell"));
    }
    app.preferences.visible = false;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        },
        |ui| app.workspace_sidebars(ui),
    );
    output.textures_delta.clear();
    assert_eq!(prompt_name(&app), Some("kept"));
    assert_eq!(app.pending_delete, [PathBuf::from("/a/old")]);
}

#[test]
fn inline_rename_saves_with_enter_and_cancels_with_escape() {
    for surface in [
        RenameSurface::Workspace,
        RenameSurface::Pane,
        RenameSurface::Sidebar,
    ] {
        for save in [false, true] {
            let (mut app, ctx, _dir) = fixture();
            app.state
                .sessions
                .push(session_fixture("named", SessionKind::Shell));
            let (jobs, requests) = mpsc::channel();
            app.jobs = jobs.into();
            app.begin_rename("named", surface);
            let rect = egui::Rect::from_min_size(egui::pos2(8.0, 8.0), egui::vec2(220.0, 24.0));
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(260.0, 80.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        app.inline_rename(crate::workspace_ui::InlineRenameInput {
                            ui,
                            sid: "named",
                            surface,
                            rect,
                        })
                    },
                );
                output.textures_delta.clear();
            };
            frame(vec![]);
            frame(vec![
                egui::Event::Text("New title".into()),
                egui::Event::Key {
                    key: if save {
                        egui::Key::Enter
                    } else {
                        egui::Key::Escape
                    },
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::default(),
                },
            ]);
            assert!(app.rename_session.is_none());
            assert!(ctx.input(|input| {
                !input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Text(_) | egui::Event::Key { .. }))
            }));
            if save {
                let Ok(Job::Control(request, _)) = requests.try_recv() else {
                    panic!("Inline rename should save")
                };
                assert!(
                    matches!(*request,Request::Rename {ref session,ref label} if session=="named"&&label=="New title")
                );
            } else {
                assert!(requests.try_recv().is_err());
            }
        }
    }
}

#[test]
fn escape_in_a_history_rename_cancels_it() {
    let (mut app, ctx, _dir) = fixture();
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    app.state.sessions = vec![ended_session_fixture()];
    app.state.agents = vec![stopped_agent_fixture()];
    app.preferences.right_projects = false;
    app.preferences.tool = SidebarTool::History;
    app.preferences.visible = true;
    app.begin_rename("named", RenameSurface::Sidebar);
    let frame = |app: &mut App, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 700.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                app.dispatch_shortcuts(ui.ctx(), true);
                app.workspace_sidebars(ui);
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut app, Vec::new());
    frame(&mut app, vec![egui::Event::Text("foo".into())]);
    assert!(app.rename_painted, "the History row shows the field");
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, vec![escape]);
    assert!(app.rename_session.is_none());
    let renamed = std::iter::from_fn(|| requests.try_recv().ok()).any(
        |job| matches!(job, Job::Control(request, _) if matches!(*request, Request::Rename { .. })),
    );
    assert!(!renamed, "Esc cancels the rename");
}

#[test]
fn rename_targets_the_requested_session() {
    let (mut app, _, _dir) = fixture();
    app.state
        .sessions
        .push(session_fixture("named", SessionKind::Shell));
    app.active_session = Some("different".into());
    app.begin_rename("named", RenameSurface::Sidebar);
    assert_eq!(app.rename_session, Some(("named".into(), "named".into())));
    assert!(app.rename_focus);
}

/// Project "a" with one workspace tab; returns that tab's id.
fn one_tab_project(app: &mut App) -> String {
    let workspace = Workspace::from_layout(egui_dock::DockState::new(vec![Tab::Terminal(
        "named".into(),
    )]));
    let tab = workspace.tabs[0].id.clone();
    app.layouts.insert("a".into(), workspace);
    tab
}

#[test]
fn starting_one_inline_rename_commits_the_others() {
    let (mut app, _, _dir) = fixture();
    app.state
        .sessions
        .push(session_fixture("named", SessionKind::Shell));
    let tab = one_tab_project(&mut app);
    app.begin_group_rename("a", &tab, "Team".into());
    app.begin_rename("named", RenameSurface::Pane);
    assert!(app.rename_group.is_none());
    assert_eq!(app.layouts["a"].tabs[0].name.as_deref(), Some("Team"));
    app.begin_group_rename("a", &tab, "Other".into());
    assert!(app.rename_session.is_none());
    assert!(!app.rename_focus);
    app.project_names.draft = Some(crate::sidebar_ui::RenameDraft {
        id: "a".into(),
        text: "a".into(),
        painted: true,
    });
    app.begin_rename("named", RenameSurface::Pane);
    assert!(app.project_names.draft.is_none());
    assert!(app.rename_group.is_none());
    assert!(app.rename_session.is_some());
}

#[test]
fn group_rename_blocks_terminal_input_and_ends_when_its_field_stops_painting() {
    let (mut app, ctx, _dir) = fixture();
    let tab = one_tab_project(&mut app);
    assert!(app.terminal_input_enabled("shell"));
    app.begin_group_rename("a", &tab, "Team".into());
    assert!(app.rename_blocks_input());
    assert!(!app.terminal_input_enabled("shell"));
    // The first frame has no field yet (the menu paints after its slot).
    app.note_rename_frame(&ctx);
    assert!(app.rename_group.is_some());
    // The tab node is gone or hidden: the next frame without a field commits.
    app.note_rename_frame(&ctx);
    assert!(app.rename_group.is_none());
    assert_eq!(app.layouts["a"].tabs[0].name.as_deref(), Some("Team"));
    assert!(app.terminal_input_enabled("shell"));
    // A rename whose tab was closed ends without writing anything.
    app.begin_group_rename("a", "closed-tab", "Gone".into());
    app.note_rename_frame(&ctx);
    app.note_rename_frame(&ctx);
    assert!(app.rename_group.is_none());
}

#[test]
fn ending_a_session_rename_resets_its_field_state() {
    let (mut app, _, _dir) = fixture();
    app.state
        .sessions
        .push(session_fixture("named", SessionKind::Shell));
    app.begin_rename("named", RenameSurface::Workspace);
    app.rename_missed = true;
    app.rename_seen = true;
    app.rename_field_id = Some(egui::Id::unique("old-field"));
    app.begin_workspace_close_tabs("a", Vec::new());
    assert!(app.rename_session.is_none());
    assert!(!app.rename_focus);
    assert!(!app.rename_missed);
    assert!(!app.rename_seen);
    assert!(app.rename_field_id.is_none());
}

fn layout_dialog_frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    let raw = egui::RawInput {
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| app.layout_save_dialog(ui.ctx()));
    output.textures_delta.clear();
}

fn enter_key() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn save_layout_dialog_stays_open_until_a_name_is_saved() {
    let (mut app, ctx, _dir) = fixture();
    app.save_layout_dialog();
    // The Enter that chose the palette row does not save or close it.
    layout_dialog_frame(&mut app, &ctx, vec![enter_key()]);
    for _ in 0..3 {
        layout_dialog_frame(&mut app, &ctx, Vec::new());
    }
    assert!(
        app.layout_save_name.is_some(),
        "the dialog closed by itself"
    );
    layout_dialog_frame(&mut app, &ctx, vec![egui::Event::Text("wide".into())]);
    layout_dialog_frame(&mut app, &ctx, vec![enter_key()]);
    assert!(app.layout_save_name.is_none());
    assert!(app.preferences.named_layouts.contains_key("wide"));
}

#[test]
fn ask_agent_sends_nothing_after_the_agent_exited() {
    let (mut app, _ctx, _dir) = fixture();
    // "shell" has no live agent (the agent exited after the dialog opened).
    app.state
        .sessions
        .push(session_fixture("shell", SessionKind::Shell));
    app.active_session = None;
    let mut ask = crate::palette::AskAgent::default();
    ask.prompt = "why does `rm -rf build` fail?".into();
    ask.target = Some("shell".into());
    app.send_ask(&ask, true);
    assert!(app.info.is_some(), "the user sees why nothing was sent");
    assert_eq!(app.active_session, None, "no jump to the shell");
}
