use super::*;

#[test]
#[cfg(feature = "test-support")]
fn explorer_toolbar_controls_share_one_row() {
    let (mut app, ctx, _dir) = fixture();
    app.preferences.tool = SidebarTool::Explorer;
    app.preferences.explorer_search_mode = crate::preferences::ExplorerSearchMode::Contents;
    let cwd = std::path::PathBuf::from("/a");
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
    output.textures_delta.clear();
    for names in [
        [
            "explorer-new-file",
            "explorer-new-folder",
            "explorer-collapse",
            "explorer-refresh",
            "explorer-show-ignored",
            "explorer-more",
        ]
        .as_slice(),
        [
            "explorer-search",
            "explorer-match-case",
            "explorer-whole-word",
            "explorer-regex",
        ]
        .as_slice(),
    ] {
        let mut centers = Vec::new();
        for name in names {
            let rect = app
                .fixture_rect(&ctx, name)
                .unwrap_or_else(|| panic!("missing {name}"));
            centers.push((name, rect[1] + rect[3] / 2.0, rect[3]));
        }
        let (_, base, base_h) = centers[0];
        for (name, center, height) in &centers {
            assert!(
                (center - base).abs() < 1.0,
                "{name} center {center} should equal {base}"
            );
            assert!(
                (height - base_h).abs() < 1.0,
                "{name} height {height} should equal {base_h}"
            );
        }
    }
    let icons = app
        .fixture_rect(&ctx, "explorer-new-file")
        .expect("new file");
    let search = app.fixture_rect(&ctx, "explorer-search").expect("search");
    assert!(
        search[1] < icons[1] + icons[3] + 12.0,
        "search row stays under the toolbar, icons={} search={}",
        icons[1],
        search[1]
    );
}

#[test]
#[cfg(feature = "test-support")]
fn contents_search_queues_a_query() {
    let (mut app, ctx, _dir) = fixture();
    app.preferences.tool = SidebarTool::Explorer;
    app.preferences.explorer_search_mode = crate::preferences::ExplorerSearchMode::Contents;
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    let cwd = std::path::PathBuf::from("/a");
    let draw = |app: &mut App| {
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
        output.textures_delta.clear();
    };
    draw(&mut app);
    assert!(requests.try_recv().is_err(), "empty query queued a search");
    app.explorer_query = "needle".into();
    draw(&mut app);
    let job = requests
        .try_recv()
        .expect("non-empty query queues a search");
    assert!(matches!(job, Job::Search { .. }));
}

#[test]
#[cfg(feature = "test-support")]
fn contents_search_runs_again_in_another_folder() {
    let (mut app, ctx, _dir) = fixture();
    app.preferences.tool = SidebarTool::Explorer;
    app.preferences.explorer_search_mode = crate::preferences::ExplorerSearchMode::Contents;
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    app.explorer_query = "needle".into();
    let draw = |app: &mut App, cwd: &std::path::Path| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(360.0, 220.0),
                )),
                ..Default::default()
            },
            |ui| app.explorer_toolbar(ui, cwd),
        );
        output.textures_delta.clear();
    };
    draw(&mut app, std::path::Path::new("/a"));
    assert!(matches!(requests.try_recv(), Ok(Job::Search { .. })));
    draw(&mut app, std::path::Path::new("/a"));
    assert!(requests.try_recv().is_err(), "same folder and query");
    // The same query in another project searches that project.
    draw(&mut app, std::path::Path::new("/b"));
    let Ok(Job::Search { root, .. }) = requests.try_recv() else {
        panic!("another folder queues a search");
    };
    assert_eq!(root, PathBuf::from("/b"));
}

#[test]
fn explorer_prepared_rows_reuse_listings_and_refresh_expansion_and_content() {
    let (mut app, _, _dir) = fixture();
    let root = PathBuf::from("/a");
    let folder = root.join("folder");
    app.dirs.insert(
        root.clone(),
        vec![
            terminator_git::Entry {
                path: folder.clone(),
                directory: true,
                ignored: false,
            },
            terminator_git::Entry {
                path: root.join("ignored.rs"),
                directory: false,
                ignored: true,
            },
        ],
    );
    app.dirs.insert(
        folder.clone(),
        vec![terminator_git::Entry {
            path: folder.join("file.rs"),
            directory: false,
            ignored: false,
        }],
    );
    let rows = app.explorer_rows(&root);
    assert_eq!(rows.len(), 1);
    assert!(std::sync::Arc::ptr_eq(&rows, &app.explorer_rows(&root)));
    app.expanded_dirs.insert(folder.clone());
    let expanded = app.explorer_rows(&root);
    assert_eq!(expanded.len(), 2);
    assert_eq!(expanded[1].depth, 1);
    app.visible_dirs.clear();
    assert!(std::sync::Arc::ptr_eq(&expanded, &app.explorer_rows(&root)));
    assert_eq!(app.visible_dirs, [root.clone(), folder.clone()]);
    app.preferences.show_ignored = true;
    assert_eq!(app.explorer_rows(&root).len(), 3);
    app.explorer_query = "missing".into();
    assert_eq!(app.explorer_rows(&root).len(), 0); // no folder without a match
    app.explorer_query.clear();
    app.dirs.get_mut(&folder).unwrap()[0].path = folder.join("changed.rs");
    app.sidebar_cache.get_mut().clear_files();
    assert_eq!(app.explorer_rows(&root)[1].label, "changed.rs");
}

#[test]
fn reveal_current_file_opens_ancestors_and_shows_ignored_target() {
    let (mut app, ctx, _dir) = fixture();
    let root = PathBuf::from("/a");
    let src = root.join("src");
    let deep = src.join("deep");
    let file = deep.join("agents.rs");
    app.layouts.insert(
        "a".into(),
        Workspace::from_layout(egui_dock::DockState::new(vec![Tab::NativeEditor {
            path: file.clone(),
        }])),
    );
    app.selected = Some("a".into());
    app.active_session = None;
    app.non_terminal_selected = true;
    app.preferences.explorer_search_mode = ExplorerSearchMode::Contents;
    app.explorer_query = "different".into();
    app.dirs.insert(
        root.clone(),
        vec![terminator_git::Entry {
            path: src.clone(),
            directory: true,
            ignored: false,
        }],
    );
    app.dirs.insert(
        src.clone(),
        vec![terminator_git::Entry {
            path: deep.clone(),
            directory: true,
            ignored: true,
        }],
    );
    app.dirs.insert(
        deep.clone(),
        vec![terminator_git::Entry {
            path: file.clone(),
            directory: false,
            ignored: true,
        }],
    );
    let host = egui::Id::unique("left-explorer");
    assert!(app.reveal_current_file_in_explorer(host));
    assert!(app.expanded_dirs.contains(&src));
    assert!(app.expanded_dirs.contains(&deep));
    assert_eq!(
        app.preferences.explorer_search_mode,
        ExplorerSearchMode::Names
    );
    assert_eq!(app.explorer_query.len(), 0);
    assert!(app.explorer_rows(&root).iter().any(|row| row.path == file));
    assert!(
        app.explorer_reveal
            .as_ref()
            .is_some_and(|reveal| reveal.pending_scroll)
    );
    let mut long_root: Vec<terminator_git::Entry> = (0..40)
        .map(|index| terminator_git::Entry {
            path: root.join(format!("before-{index:02}.rs")),
            directory: false,
            ignored: false,
        })
        .collect();
    long_root.push(terminator_git::Entry {
        path: src.clone(),
        directory: true,
        ignored: false,
    });
    app.dirs.insert(root, long_root);
    app.sidebar_cache.get_mut().clear_files();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(500.0, 280.0),
            )),
            ..Default::default()
        },
        |ui| {
            app.explorer_reveal.as_mut().unwrap().host = ui.scope_id();
            app.sidebar_tool(SidebarTool::Explorer, ui);
        },
    );
    output.textures_delta.clear();
    assert!(!app.explorer_reveal.as_ref().unwrap().pending_scroll);
}

#[test]
fn reveal_is_unavailable_for_shell_or_file_outside_project() {
    let (mut app, _, _dir) = fixture();
    let root = PathBuf::from("/a");
    app.layouts.insert(
        "a".into(),
        Workspace::from_layout(egui_dock::DockState::new(vec![Tab::Terminal(
            "shell".into(),
        )])),
    );
    app.state
        .sessions
        .push(session_fixture("shell", SessionKind::Shell));
    app.active_session = Some("shell".into());
    assert!(app.explorer_reveal_candidate().is_none());
    app.layouts.insert(
        "a".into(),
        Workspace::from_layout(egui_dock::DockState::new(vec![Tab::NativeEditor {
            path: PathBuf::from("/outside/file.rs"),
        }])),
    );
    app.active_session = None;
    app.non_terminal_selected = true;
    assert!(app.explorer_reveal_candidate().is_none());
    app.layouts.insert(
        "a".into(),
        Workspace::from_layout(egui_dock::DockState::new(vec![Tab::NativeEditor {
            path: root.join("src/file.rs"),
        }])),
    );
    assert!(app.explorer_reveal_candidate().is_some());
}

#[test]
fn search_results_preserve_headers_and_row_heights_when_clipped() {
    let (mut app, ctx, _dir) = fixture();
    app.explorer_search = (0..50)
        .map(|i| search::Hit {
            path: PathBuf::from(format!("/a/{}.rs", i / 5)),
            line: i + 1,
            column: 0,
            text: format!("hit {i}"),
        })
        .collect();
    let mut heights = Vec::new();
    for clipped in [false, true] {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(300.0);
            ui.set_clip_rect(if clipped {
                egui::Rect::NOTHING
            } else {
                egui::Rect::EVERYTHING
            });
            let start = ui.next_widget_position().y;
            app.explorer_results(ui, Path::new("/a"));
            heights.push(ui.next_widget_position().y - start);
        });
        output.textures_delta.clear();
    }
    assert_eq!(heights[0], heights[1]);
    assert!(heights[0] > 50.0 * 20.0); // includes all ten file headers
}

#[test]
#[cfg(feature = "test-support")]
fn contents_hit_click_opens_the_file_at_the_match() {
    for native in [true, false] {
        let (mut app, ctx, dir) = fixture();
        let (jobs, received) = mpsc::channel();
        app.jobs = jobs.into();
        // Wider than both clicks on a slow runner.
        ctx.options_mut(|options| options.input_options.max_double_click_delay = 60.0);
        app.state.settings.editor_mode = if native {
            EditorMode::Native
        } else {
            EditorMode::Embedded
        };
        let path = dir.path().join("lib.rs");
        app.explorer_search = vec![search::Hit {
            path: path.clone(),
            line: 12,
            column: 4,
            text: "let needle = 1;".into(),
        }];
        let draw = |app: &mut App, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(300.0, 200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.explorer_results(ui, dir.path()),
            );
            output.textures_delta.clear();
        };
        draw(&mut app, vec![]);
        let row = app
            .fixture_rect(&ctx, &format!("search-hit:{}:12", path.display()))
            .expect("hit row");
        let pos = egui::pos2(row[0] + row[2] / 2.0, row[1] + row[3] / 2.0);
        draw(&mut app, vec![egui::Event::PointerMoved(pos)]);
        // A double-click on the hit opens it once.
        for pressed in [true, false, true, false] {
            draw(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                }],
            );
        }
        let creates: Vec<_> = received
            .try_iter()
            .filter_map(|job| match job {
                Job::Control(request, _) => match *request {
                    Request::Create { file, line, .. } => Some((file, line)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        if native {
            // Zero-based line; the UTF-16 column puts the caret on the match.
            assert_eq!(app.native_pending_line.get(&path), Some(&11));
            assert_eq!(app.native_pending_col.get(&path), Some(&4));
            assert_eq!(creates.len(), 0);
        } else {
            assert_eq!(creates, [(Some(path.clone()), Some(12))]);
        }
    }
}

#[test]
fn accepted_filesystem_refresh_replaces_prepared_git_and_explorer_data() {
    let (mut app, ctx, _dir) = fixture();
    let root = PathBuf::from("/a");
    let context = services::ContextData {
        cwd: root.clone(),
        root: Some(root.clone()),
        perforce: None,
        git_dirs: vec![],
        branch: "main".into(),
        changes: vec![],
        decorations: HashMap::default(),
        stats: HashMap::default(),
        error: None,
    };
    app.dirs.insert(root.clone(), vec![]);
    let rows = app.explorer_rows(&root);
    app.sidebar_cache.get_mut().git =
        Some(std::sync::Arc::new(sidebar_ui::PreparedGit::new(&context)));
    app.refresh_generation = 7;
    app.refresh_request = Some(refresh::Request {
        cwd: root.clone(),
        generation: 7,
        directories: vec![root.clone()],
        include_stats: false,
    });
    app.update_tx
        .send(Update::Refresh(6, context.clone(), vec![], false))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert!(std::sync::Arc::ptr_eq(&rows, &app.explorer_rows(&root)));
    assert!(app.sidebar_cache.borrow().git.is_some());
    app.update_tx
        .send(Update::Refresh(
            7,
            context,
            vec![(
                root.clone(),
                Ok(vec![terminator_git::Entry {
                    path: root.join("new.rs"),
                    directory: false,
                    ignored: false,
                }]),
            )],
            false,
        ))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert!(app.sidebar_cache.borrow().git.is_none());
    let updated = app.explorer_rows(&root);
    assert!(!std::sync::Arc::ptr_eq(&rows, &updated));
    assert_eq!(updated[0].label, "new.rs");
}

#[test]
fn explorer_click_on_a_dirty_html_file_opens_the_browser() {
    let (mut app, ctx, dir) = fixture();
    let path = dir.path().join("page.html");
    fs::write(&path, "<html></html>").unwrap();
    app.dirs.insert(
        dir.path().into(),
        vec![terminator_git::Entry {
            path: path.clone(),
            directory: false,
            ignored: false,
        }],
    );
    app.context = Some(services::ContextData {
        cwd: dir.path().into(),
        root: Some(dir.path().into()),
        perforce: None,
        git_dirs: vec![],
        branch: "main".into(),
        changes: vec![terminator_git::Change {
            path: path.clone(),
            status: " M".into(),
        }],
        decorations: std::collections::HashMap::from([(path.clone(), 'M')]),
        stats: HashMap::default(),
        error: None,
    });
    let (jobs, requests) = mpsc::channel();
    app.jobs = jobs.into();
    let mut draw = |events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(260.0, 80.0),
                )),
                events,
                ..Default::default()
            },
            |ui| app.tree(ui, dir.path(), 0),
        );
        output.textures_delta.clear();
    };
    draw(vec![]);
    let pos = egui::pos2(55.0, 12.0);
    draw(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        }]);
    }
    let expected = Tab::browser_file(std::path::absolute(&path).unwrap_or(path));
    // `process_updates` is budget-limited (2ms/64 items per call, like one
    // production frame) and drains background service updates before the
    // click's update. On a loaded runner the click can be deferred past a
    // single call, so pump until it lands instead of asserting after one.
    for _ in 0..100 {
        drain_updates(&mut app, &ctx);
        if app.layouts["a"].contains(&expected) {
            break;
        }
    }
    assert!(app.layouts["a"].contains(&expected));
    assert!(!requests.try_iter().any(|job| matches!(job, Job::Diff(_))));
}

#[test]
fn explorer_single_click_opens_an_editor_tab_across_the_entire_row() {
    for x in [12.0, 55.0, 230.0] {
        let (mut app, ctx, dir) = fixture();
        app.state.settings.editor_mode = EditorMode::Embedded;
        let path = dir.path().join(".gitkeep");
        fs::write(&path, "").unwrap();
        app.dirs.insert(
            dir.path().into(),
            vec![terminator_git::Entry {
                path: path.clone(),
                directory: false,
                ignored: false,
            }],
        );
        let (jobs, received) = mpsc::channel();
        app.jobs = jobs.into();
        let mut draw = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(260.0, 80.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.tree(ui, dir.path(), 0),
            );
            output.textures_delta.clear();
        };
        draw(vec![]);
        let pos = egui::pos2(x, 12.0);
        draw(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            }]);
        }
        let Ok(Job::Control(request, After::Workspace(_, _))) = received.try_recv() else {
            panic!("A single click at x={x} should open an editor tab");
        };
        assert!(
            matches!(*request, Request::Create { file: Some(ref file), editor: true, ref project, .. } if file == &path && project == "a")
        );
        assert!(
            received.try_recv().is_err(),
            "One click should create only one tab"
        );
    }
}

#[test]
fn failed_directory_refresh_preserves_cached_entries_until_retry_succeeds() {
    let (mut app, ctx, _dir) = fixture();
    let path = PathBuf::from("/a");
    let cached = terminator_git::Entry {
        path: path.join("retained.rs"),
        directory: false,
        ignored: false,
    };
    app.dirs.insert(path.clone(), vec![cached]);
    app.refresh_generation = 7;
    app.refresh_request = Some(refresh::Request {
        cwd: path.clone(),
        generation: 7,
        directories: vec![path.clone()],
        include_stats: false,
    });
    let context = services::ContextData {
        cwd: path.clone(),
        root: None,
        perforce: None,
        git_dirs: vec![],
        branch: String::new(),
        changes: vec![],
        decorations: HashMap::default(),
        stats: HashMap::default(),
        error: None,
    };
    app.update_tx
        .send(Update::Refresh(
            7,
            context.clone(),
            vec![(
                path.clone(),
                Err(services::DirectoryError {
                    path: path.clone(),
                    kind: std::io::ErrorKind::PermissionDenied,
                    message: "Fixture access revoked".into(),
                }),
            )],
            false,
        ))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert_eq!(app.dirs[&path].len(), 1);
    assert!(app.directory_errors.contains_key(&path));
    app.update_tx
        .send(Update::Refresh(
            7,
            context,
            vec![(path.clone(), Ok(vec![]))],
            false,
        ))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert_eq!(app.dirs[&path].len(), 0);
    assert!(!app.directory_errors.contains_key(&path));
}

#[test]
fn early_directory_preview_shows_entries_and_preserves_cached_ignores() {
    let (mut app, ctx, _dir) = fixture();
    let path = PathBuf::from("/a");
    app.refresh_generation = 7;
    app.refresh_request = Some(refresh::Request {
        cwd: path.clone(),
        generation: 7,
        directories: vec![path.clone()],
        include_stats: false,
    });
    let entry = terminator_git::Entry {
        path: path.join("ready.md"),
        directory: false,
        ignored: false,
    };
    app.update_tx
        .send(Update::DirectoryPreview(
            7,
            path.clone(),
            path.clone(),
            Ok(vec![entry.clone()]),
        ))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert_eq!(app.dirs[&path][0].path, entry.path);
    assert!(app.context.is_none());

    app.dirs.get_mut(&path).unwrap()[0].ignored = true;
    app.update_tx
        .send(Update::DirectoryPreview(
            7,
            path.clone(),
            path.clone(),
            Ok(vec![entry]),
        ))
        .unwrap();
    app.update_tx
        .send(Update::DirectoryPreview(
            6,
            path.clone(),
            path.join("stale"),
            Ok(vec![]),
        ))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert!(app.dirs[&path][0].ignored);
    assert!(!app.dirs.contains_key(&path.join("stale")));
}

#[test]
fn stale_refresh_is_ignored_even_for_same_directory() {
    let (mut app, ctx, _dir) = fixture();
    app.refresh_generation = 3;
    app.refresh_request = Some(refresh::Request {
        cwd: "/a".into(),
        generation: 3,
        directories: vec![],
        include_stats: false,
    });
    app.update_tx
        .send(Update::Refresh(
            2,
            services::ContextData {
                cwd: "/a".into(),
                root: None,
                perforce: None,
                git_dirs: vec![],
                branch: "stale".into(),
                changes: vec![],
                decorations: HashMap::default(),
                stats: HashMap::default(),
                error: None,
            },
            vec![],
            false,
        ))
        .unwrap();
    drain_updates(&mut app, &ctx);
    assert!(app.context.is_none());
}

/// A tree with a folder (`src` holding `main.rs`) and two files, drawn
/// headless; returns the frame driver.
fn keyboard_tree() -> (App, egui::Context, tempfile::TempDir) {
    let (mut app, ctx, dir) = fixture();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    for file in ["src/main.rs", "a.rs", "b.rs"] {
        fs::write(root.join(file), "").unwrap();
    }
    let entry = |path: &str, directory| terminator_git::Entry {
        path: root.join(path),
        directory,
        ignored: false,
    };
    app.dirs.insert(
        root.into(),
        vec![
            entry("src", true),
            entry("a.rs", false),
            entry("b.rs", false),
        ],
    );
    app.dirs
        .insert(root.join("src"), vec![entry("src/main.rs", false)]);
    let (jobs, _received) = mpsc::channel();
    app.jobs = jobs.into();
    (app, ctx, dir)
}

struct DrawTreeInput<'a> {
    app: &'a mut App,
    ctx: &'a egui::Context,
    root: &'a std::path::Path,
    events: Vec<egui::Event>,
}

fn draw_tree(input: DrawTreeInput<'_>) {
    let DrawTreeInput {
        app,
        ctx,
        root,
        events,
    } = input;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(260.0, 200.0),
            )),
            events,
            ..Default::default()
        },
        |ui| app.tree(ui, root, 0),
    );
    output.textures_delta.clear();
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

struct ClickRowInput<'a> {
    app: &'a mut App,
    ctx: &'a egui::Context,
    root: &'a std::path::Path,
    y: f32,
}

fn click_row(input: ClickRowInput<'_>) {
    let ClickRowInput { app, ctx, root, y } = input;
    let pos = egui::pos2(60.0, y);
    draw_tree(DrawTreeInput {
        app,
        ctx,
        root,
        events: vec![egui::Event::PointerMoved(pos)],
    });
    for pressed in [true, false] {
        draw_tree(DrawTreeInput {
            app,
            ctx,
            root,
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            }],
        });
    }
}

#[test]
fn explorer_keyboard_walks_selects_and_acts_on_the_tree() {
    let (mut app, ctx, dir) = keyboard_tree();
    let root = dir.path().to_path_buf();
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    // Clicking the folder selects it, expands it, and focuses the tree.
    click_row(ClickRowInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        y: 12.0,
    });
    assert_eq!(app.explorer_selection, [root.join("src")]);
    assert!(app.expanded_dirs.contains(&root.join("src")));
    let none = egui::Modifiers::NONE;
    let press = |app: &mut App, event| {
        draw_tree(DrawTreeInput {
            app,
            ctx: &ctx,
            root: &root,
            events: vec![event],
        })
    };
    press(&mut app, key(egui::Key::ArrowDown, none));
    assert_eq!(app.explorer_selection, [root.join("src/main.rs")]);
    // Left on a file selects its folder; Left again collapses it.
    press(&mut app, key(egui::Key::ArrowLeft, none));
    assert_eq!(app.explorer_selection, [root.join("src")]);
    press(&mut app, key(egui::Key::ArrowLeft, none));
    assert!(!app.expanded_dirs.contains(&root.join("src")));
    press(&mut app, key(egui::Key::ArrowDown, none));
    press(&mut app, key(egui::Key::ArrowDown, egui::Modifiers::SHIFT));
    assert_eq!(
        app.explorer_selection,
        [root.join("a.rs"), root.join("b.rs")]
    );
    // Delete asks once for the whole selection.
    press(&mut app, key(egui::Key::Delete, none));
    assert_eq!(app.pending_delete, [root.join("a.rs"), root.join("b.rs")]);
    // F2 renames the cursor row.
    press(&mut app, key(egui::Key::F2, none));
    assert!(matches!(
        &app.name_prompt,
        Some(workspace_ops::NamePrompt::Rename { from, dir: false, .. }) if *from == root.join("b.rs")
    ));
}

#[test]
fn explorer_type_to_search_selects_the_next_match() {
    let (mut app, ctx, dir) = keyboard_tree();
    let root = dir.path().to_path_buf();
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    click_row(ClickRowInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        y: 12.0,
    });
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![egui::Event::Text("b".into())],
    });
    assert_eq!(app.explorer_selection, [root.join("b.rs")]);
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
    });
    assert_eq!(app.explorer_speed.len(), 0);
}

#[test]
fn home_end_and_search_arrows_jump_between_rows() {
    let (mut app, ctx, dir) = keyboard_tree();
    let root = dir.path().to_path_buf();
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    // Rows: src, src/main.rs, a.rs, b.rs.
    click_row(ClickRowInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        y: 12.0,
    });
    let none = egui::Modifiers::NONE;
    let press = |app: &mut App, event| {
        draw_tree(DrawTreeInput {
            app,
            ctx: &ctx,
            root: &root,
            events: vec![event],
        })
    };
    press(&mut app, key(egui::Key::End, none));
    assert_eq!(app.explorer_selection, [root.join("b.rs")]);
    press(&mut app, key(egui::Key::Home, none));
    assert_eq!(app.explorer_selection, [root.join("src")]);
    press(&mut app, key(egui::Key::PageDown, none));
    assert_eq!(app.explorer_selection, [root.join("b.rs")]);
    press(&mut app, key(egui::Key::Home, none));
    // While type-to-search is live, arrows step between matches and wrap.
    press(&mut app, egui::Event::Text(".rs".into()));
    assert_eq!(app.explorer_selection, [root.join("src/main.rs")]);
    press(&mut app, key(egui::Key::ArrowDown, none));
    assert_eq!(app.explorer_selection, [root.join("a.rs")]);
    press(&mut app, key(egui::Key::ArrowDown, none));
    press(&mut app, key(egui::Key::ArrowDown, none));
    assert_eq!(app.explorer_selection, [root.join("src/main.rs")]);
    press(&mut app, key(egui::Key::ArrowUp, none));
    assert_eq!(app.explorer_selection, [root.join("b.rs")]);
}

#[test]
fn command_click_toggles_and_shift_click_extends_without_opening() {
    let (mut app, _ctx, dir) = keyboard_tree();
    let root = dir.path();
    let rows = app.explorer_rows(root);
    assert!(app.explorer_click(&rows, &root.join("src"), egui::Modifiers::NONE));
    assert!(!app.explorer_click(&rows, &root.join("b.rs"), egui::Modifiers::SHIFT));
    assert_eq!(
        app.explorer_selection,
        [root.join("src"), root.join("a.rs"), root.join("b.rs")]
    );
    assert!(!app.explorer_click(&rows, &root.join("a.rs"), egui::Modifiers::COMMAND));
    assert_eq!(
        app.explorer_selection,
        [root.join("src"), root.join("b.rs")]
    );
}

#[test]
fn moving_a_folder_carries_open_buffers_selection_and_expansion() {
    let (mut app, _ctx, dir) = keyboard_tree();
    let root = dir.path();
    let old = root.join("src/main.rs");
    app.native_docs.insert(
        old.clone(),
        crate::native_editor::NativeDoc::new(old.clone(), false),
    );
    app.expanded_dirs.insert(root.join("src"));
    app.explorer_selection = vec![old.clone()];
    app.remap_moved_path(&root.join("src"), &root.join("lib"));
    let new = root.join("lib/main.rs");
    assert!(app.native_docs.contains_key(&new));
    assert_eq!(
        app.native_docs.get(&new).map(|doc| doc.path.clone()),
        Some(new.clone())
    );
    assert!(!app.native_docs.contains_key(&old));
    assert_eq!(app.explorer_selection, [new]);
    assert!(app.expanded_dirs.contains(&root.join("lib")));
}

#[test]
#[cfg(feature = "test-support")]
fn rename_and_new_items_edit_inline_in_the_tree() {
    let (mut app, ctx, dir) = keyboard_tree();
    let (jobs, received) = mpsc::channel();
    app.jobs = jobs.into();
    let root = dir.path().to_path_buf();
    let rect = |app: &App, name: &str| {
        app.fixture_rect(&ctx, name)
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let center_y = |r: [f32; 4]| r[1] + r[3] / 2.0;
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    let a_row = rect(&app, "explorer-file:a.rs");
    let b_row = rect(&app, "explorer-file:b.rs");
    // Rename edits the row itself, with the stem selected so typing
    // replaces it; the rows below keep their place.
    app.open_name_prompt(workspace_ops::NamePrompt::Rename {
        from: root.join("a.rs"),
        name: "a.rs".into(),
        dir: false,
    });
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    let field = center_y(rect(&app, "explorer-name-field"));
    assert!(
        (a_row[1]..a_row[1] + a_row[3]).contains(&field),
        "{field} in {a_row:?}"
    );
    assert_eq!(rect(&app, "explorer-file:b.rs"), b_row);
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![egui::Event::Text("c".into())],
    });
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    });
    assert!(app.name_prompt.is_none());
    assert!(received.try_iter().any(|job| matches!(
        job,
        crate::Job::Workspace(_, workspace_ops::Op::Rename { from, to })
            if from == root.join("a.rs") && to == root.join("c.rs")
    )));
    // New file in a collapsed folder opens it and adds a row right under
    // it; Escape cancels without creating anything.
    app.open_name_prompt(workspace_ops::NamePrompt::File {
        dir: root.join("src"),
        name: String::new(),
    });
    assert!(app.expanded_dirs.contains(&root.join("src")));
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    let field = center_y(rect(&app, "explorer-name-field"));
    let main = rect(&app, "explorer-file:main.rs");
    assert!(field < main[1], "new row sits above the folder's files");
    assert!(field > a_row[1], "and below the folder row");
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
    });
    assert!(app.name_prompt.is_none());
    assert!(received.try_iter().next().is_none());
}

#[test]
fn single_child_folder_chains_show_as_one_compact_row() {
    let (mut app, _ctx, dir) = fixture();
    let root = dir.path().to_path_buf();
    let entry = |path: &str, directory| terminator_git::Entry {
        path: root.join(path),
        directory,
        ignored: false,
    };
    app.dirs.insert(
        root.clone(),
        vec![entry("java", true), entry("a.rs", false)],
    );
    app.dirs
        .insert(root.join("java"), vec![entry("java/com", true)]);
    app.dirs
        .insert(root.join("java/com"), vec![entry("java/com/example", true)]);
    app.dirs.insert(
        root.join("java/com/example"),
        vec![entry("java/com/example/App.java", false)],
    );
    let labels = |app: &mut App| {
        app.explorer_rows(&root)
            .iter()
            .map(|row| (row.label.clone(), row.depth))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(&mut app),
        [("java/com/example".to_owned(), 0), ("a.rs".to_owned(), 0)]
    );
    // The row stands for the deepest folder; opening it shows that
    // folder's files, and closing it closes the whole chain.
    let rows = app.explorer_rows(&root);
    let row = &rows[0];
    assert_eq!(row.path, root.join("java/com/example"));
    app.set_explorer_row_expanded(row, true);
    assert_eq!(labels(&mut app)[1], ("App.java".to_owned(), 1));
    // Expanding only the top folder (e.g. revealing a file) also opens it.
    app.set_explorer_row_expanded(row, false);
    app.expanded_dirs.insert(root.join("java"));
    assert!(app.explorer_row_expanded(row));
    app.set_explorer_row_expanded(row, false);
    assert_eq!(app.expanded_dirs.len(), 0);
    // "Compact folders" off: one row per folder again.
    app.preferences.explorer_flat_folders = true;
    assert_eq!(labels(&mut app)[0], ("java".to_owned(), 0));
}

#[test]
fn name_filter_keeps_only_folders_on_the_path_to_a_match() {
    let (mut app, _ctx, dir) = fixture();
    let root = dir.path().to_path_buf();
    let entry = |path: &str, directory| terminator_git::Entry {
        path: root.join(path),
        directory,
        ignored: false,
    };
    app.dirs.insert(
        root.clone(),
        vec![
            entry("src", true),
            entry("docs", true),
            entry("main.rs", false),
        ],
    );
    app.dirs
        .insert(root.join("src"), vec![entry("src/deep", true)]);
    app.dirs.insert(
        root.join("src/deep"),
        vec![entry("src/deep/needle.rs", false)],
    );
    app.dirs
        .insert(root.join("docs"), vec![entry("docs/guide.md", false)]);
    app.explorer_query = "needle".into();
    // Collapsed folders are searched too; "docs" and "main.rs" have no match.
    let rows = app.explorer_rows(&root);
    let labels: Vec<_> = rows
        .iter()
        .map(|row| (row.label.as_str(), row.depth))
        .collect();
    assert_eq!(labels, [("src", 0), ("deep", 1), ("needle.rs", 2)]);
    assert!(app.explorer_row_expanded(&rows[0]));
    assert_eq!(app.expanded_dirs.len(), 0);
    // A folder whose name matches shows its own contents unfiltered.
    app.explorer_query = "doc".into();
    let rows = app.explorer_rows(&root);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "docs");
    assert!(!app.explorer_row_expanded(&rows[0]));
    // Unloaded folders are listed in the background without "Loading…" rows.
    app.dirs.remove(&root.join("src/deep"));
    app.explorer_query = "needle".into();
    assert_eq!(app.explorer_rows(&root).len(), 0);
    assert!(app.visible_dirs.contains(&root.join("src/deep")));
}

#[test]
fn name_filter_finds_a_match_past_the_listed_folder_limit_after_the_walk_answers() {
    let (mut app, _ctx, dir) = fixture();
    let root = dir.path().to_path_buf();
    let entry = |path: String, directory| terminator_git::Entry {
        path: root.join(path),
        directory,
        ignored: false,
    };
    let mut top: Vec<_> = (0..600)
        .map(|index| entry(format!("a{index:03}"), true))
        .collect();
    top.push(entry("src".into(), true));
    app.dirs.insert(root.clone(), top);
    for index in 0..600 {
        let folder = format!("a{index:03}");
        app.dirs.insert(
            root.join(&folder),
            vec![entry(format!("{folder}/x.png"), false)],
        );
    }
    app.dirs
        .insert(root.join("src"), vec![entry("src/needle.rs".into(), false)]);
    app.explorer_query = "needle".into();
    // Before the walk answers, the listed-folder limit hides the match.
    app.refresh_explorer_names(&root);
    assert_eq!(app.explorer_rows(&root).len(), 0);
    let hits = crate::name_search::NameHits {
        dirs: [root.clone(), root.join("src")].into_iter().collect(),
        truncated: false,
    };
    let id = app.explorer_names.generation;
    app.handle_name_search(id, Ok(hits));
    let rows = app.explorer_rows(&root);
    let labels: Vec<_> = rows.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["src", "needle.rs"]);
}

#[test]
fn find_in_folder_scopes_the_search_to_that_folder() {
    let (mut app, _ctx, _dir) = fixture();
    // Project `a` lives at `/a`: the folder narrows Find in Files.
    app.open_find_in_folder(Path::new("/a/src/ui"));
    let find = app.find_in_files.as_ref().expect("Find in Files opens");
    assert!(find.shown);
    assert_eq!(find.root, Path::new("/a"));
    assert_eq!(find.walk_folder(), Path::new("/a/src/ui"));
    // The project root itself searches the whole project.
    app.open_find_in_folder(Path::new("/a"));
    let find = app.find_in_files.as_ref().expect("still open");
    assert_eq!(find.folder, None);
    assert_eq!(find.walk_folder(), Path::new("/a"));
}

#[test]
fn view_options_sort_folders_among_files_and_by_type() {
    let (mut app, _ctx, dir) = fixture();
    let root = dir.path().to_path_buf();
    let entry = |path: &str, directory| terminator_git::Entry {
        path: root.join(path),
        directory,
        ignored: false,
    };
    // Listings arrive folders first, natural name order.
    app.dirs.insert(
        root.clone(),
        vec![
            entry("lib", true),
            entry("b.md", false),
            entry("c.rs", false),
            entry("file10.md", false),
        ],
    );
    let labels = |app: &mut App| {
        app.explorer_rows(&root)
            .iter()
            .map(|row| row.label.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(&mut app), ["lib", "b.md", "c.rs", "file10.md"]);
    app.preferences.explorer_view.folders_mixed = true;
    assert_eq!(labels(&mut app), ["b.md", "c.rs", "file10.md", "lib"]);
    app.preferences.explorer_view.folders_mixed = false;
    app.preferences.explorer_view.sort_by_type = true;
    assert_eq!(labels(&mut app), ["lib", "b.md", "file10.md", "c.rs"]);
}

#[test]
fn undo_renames_a_moved_selection_back_once() {
    let (mut app, ctx, dir) = keyboard_tree();
    let (jobs, received) = mpsc::channel();
    app.jobs = jobs.into();
    let root = dir.path().to_path_buf();
    let (a, b) = (root.join("a.rs"), root.join("b.rs"));
    let (a2, b2) = (root.join("src/a.rs"), root.join("src/b.rs"));
    app.explorer_record_move(vec![(a.clone(), a2.clone()), (b.clone(), b2.clone())]);
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![],
    });
    click_row(ClickRowInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        y: 12.0,
    });
    draw_tree(DrawTreeInput {
        app: &mut app,
        ctx: &ctx,
        root: &root,
        events: vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    });
    let renames: Vec<_> = received
        .try_iter()
        .filter_map(|job| match job {
            crate::Job::Workspace(_, workspace_ops::Op::Rename { from, to }) => Some((from, to)),
            _ => None,
        })
        .collect();
    assert_eq!(renames, [(b2.clone(), b.clone()), (a2.clone(), a.clone())]);
    // The undo's own renames finish without becoming a new undo step.
    app.explorer_record_move(vec![(b2, b)]);
    app.explorer_record_move(vec![(a2, a)]);
    assert_eq!(app.explorer_undo.len(), 0);
    assert_eq!(app.explorer_undoing.len(), 0);
}

fn scoped_tree() -> (App, tempfile::TempDir, PathBuf) {
    let (mut app, _ctx, dir) = fixture();
    let root = dir.path().to_path_buf();
    let entry = |path: &str, directory| terminator_git::Entry {
        path: root.join(path),
        directory,
        ignored: false,
    };
    app.dirs.insert(
        root.clone(),
        vec![
            entry("docs", true),
            entry("src", true),
            entry("Cargo.lock", false),
            entry("Cargo.toml", false),
        ],
    );
    app.dirs.insert(
        root.join("src"),
        vec![entry("src/lib.rs", false), entry("src/main.rs", false)],
    );
    app.dirs
        .insert(root.join("docs"), vec![entry("docs/guide.md", false)]);
    (app, dir, root)
}

fn row_labels(app: &mut App, root: &Path) -> Vec<(String, usize)> {
    app.explorer_rows(root)
        .iter()
        .map(|row| (row.label.clone(), row.depth))
        .collect()
}

#[test]
fn lock_files_nest_under_their_manifest_until_opened() {
    let (mut app, _dir, root) = scoped_tree();
    let labels = row_labels(&mut app, &root);
    assert_eq!(labels[2], ("Cargo.toml".to_owned(), 0));
    assert_eq!(labels.len(), 3);
    let rows = app.explorer_rows(&root);
    assert!(rows[2].nests);
    app.set_explorer_row_expanded(&rows[2], true);
    let labels = row_labels(&mut app, &root);
    assert_eq!(
        labels[2..],
        [("Cargo.toml".to_owned(), 0), ("Cargo.lock".to_owned(), 1)]
    );
    app.preferences.explorer_view.nesting_off = true;
    assert_eq!(row_labels(&mut app, &root).len(), 4);
}

#[test]
fn changed_scope_shows_only_changed_files_and_their_folders() {
    let (mut app, _dir, root) = scoped_tree();
    let main = root.join("src/main.rs");
    app.context = Some(services::ContextData {
        cwd: root.clone(),
        root: Some(root.clone()),
        perforce: None,
        git_dirs: vec![],
        branch: "main".into(),
        changes: vec![terminator_git::Change {
            path: main.clone(),
            status: " M".into(),
        }],
        decorations: terminator_git::decorations(
            &root,
            &[terminator_git::Change {
                path: main,
                status: " M".into(),
            }],
        ),
        stats: HashMap::default(),
        error: None,
    });
    app.preferences.explorer_view.changed_only = true;
    assert_eq!(
        row_labels(&mut app, &root),
        [("src".to_owned(), 0), ("main.rs".to_owned(), 1)]
    );
}

#[test]
fn hidden_paths_leave_the_tree_until_ignored_files_are_shown() {
    let (mut app, _dir, root) = scoped_tree();
    let docs = root.join("docs");
    app.explorer_toggle_excluded(&docs);
    assert!(
        !row_labels(&mut app, &root)
            .iter()
            .any(|(label, _)| label == "docs")
    );
    // Shown again with ignored files, painted as ignored.
    app.preferences.show_ignored = true;
    let rows = app.explorer_rows(&root);
    let row = rows.iter().find(|row| row.path == docs).unwrap();
    assert!(row.entry.as_ref().unwrap().ignored);
    app.explorer_toggle_excluded(&docs);
    assert_eq!(app.preferences.explorer_view.excluded.len(), 0);
    app.explorer_toggle_bookmark(&docs);
    assert_eq!(
        app.preferences.explorer_bookmarks,
        std::slice::from_ref(&docs)
    );
    app.explorer_toggle_bookmark(&docs);
    assert_eq!(app.preferences.explorer_bookmarks.len(), 0);
}
