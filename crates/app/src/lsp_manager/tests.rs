use super::*;
use crate::lsp_manager::SubmitTextInput;
use crate::lsp_manager::responses::OnResponseInput;

#[test]
fn root_prefers_language_marker_over_git() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("inner/src")).expect("mkdir");
    std::fs::write(root.join("Cargo.toml"), "[package]").expect("manifest");
    std::fs::create_dir_all(root.join("inner/.git")).expect("git");
    let file = root.join("inner/src/main.rs");
    assert_eq!(project_root(&file, Language::Rust), root);
}

#[test]
fn root_falls_back_to_parent_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("lonely.py");
    assert_eq!(project_root(&file, Language::Python), dir.path());
}

#[test]
fn unsupported_language_never_syncs() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/notes.txt");
    assert!(!manager.sync_doc(&path, Language::Plain, 1));
    assert_eq!(manager.row_marks(&path).len(), 0);
    assert_eq!(manager.problems_for(&path).len(), 0);
}

#[test]
fn errors_mark_the_file_and_its_folders_but_not_warnings() {
    let mut manager = LspManager::trusting();
    let diagnostic = |severity| L::Diagnostic {
        range: L::Range {
            start: L::Position {
                line: 0,
                character: 0,
            },
            end: L::Position {
                line: 0,
                character: 1,
            },
        },
        severity: Some(severity),
        message: String::new(),
    };
    let broken = crate::test_path("/repo/src/ui/main.rs");
    let warned = crate::test_path("/repo/docs/lib.rs");
    manager
        .diagnostics
        .insert(broken.clone(), vec![diagnostic(L::Severity::Error)]);
    manager
        .diagnostics
        .insert(warned.clone(), vec![diagnostic(L::Severity::Warning)]);
    assert!(manager.has_errors_under(&broken));
    assert!(manager.has_errors_under(&crate::test_path("/repo/src")));
    assert!(manager.has_errors_under(&crate::test_path("/repo")));
    assert!(!manager.has_errors_under(&warned));
    assert!(!manager.has_errors_under(&crate::test_path("/repo/docs")));
}

#[test]
fn marks_keep_worst_severity_per_row_sorted() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/main.rs");
    manager.diagnostics.insert(
        path.clone(),
        vec![
            L::Diagnostic {
                range: L::Range {
                    start: L::Position {
                        line: 9,
                        character: 0,
                    },
                    end: L::Position {
                        line: 9,
                        character: 1,
                    },
                },
                severity: Some(L::Severity::Warning),
                message: "w".into(),
            },
            L::Diagnostic {
                range: L::Range {
                    start: L::Position {
                        line: 9,
                        character: 5,
                    },
                    end: L::Position {
                        line: 9,
                        character: 6,
                    },
                },
                severity: Some(L::Severity::Error),
                message: "e".into(),
            },
            L::Diagnostic {
                range: L::Range {
                    start: L::Position {
                        line: 2,
                        character: 0,
                    },
                    end: L::Position {
                        line: 2,
                        character: 1,
                    },
                },
                severity: None,
                message: "plain".into(),
            },
        ],
    );
    let marks = manager.row_marks(&path);
    assert_eq!(marks.len(), 2);
    assert_eq!(marks[0].line, 2);
    assert_eq!(marks[0].severity, L::Severity::Hint);
    assert_eq!(marks[1].line, 9);
    assert_eq!(marks[1].severity, L::Severity::Error);
    // Status-bar counts: one error, one warning, one unseverity'd.
    assert_eq!(manager.problem_counts(), (1, 1, 3));
    assert!(
        manager.tracked(&path) || !manager.problems_for(&path).is_empty(),
        "expected the path to be tracked or to report problems"
    );
}

#[test]
fn problem_counts_start_empty_and_untracked() {
    let manager = LspManager::trusting();
    assert_eq!(manager.problem_counts(), (0, 0, 0));
    assert!(!manager.tracked(std::path::Path::new("/tmp/never-opened.rs")));
    assert_eq!(
        manager.server_note(std::path::Path::new("/tmp/never-opened.rs")),
        None
    );
}

#[test]
fn a_missing_server_stops_per_frame_resubmits() {
    let mut manager = LspManager::trusting();
    let mut overrides = std::collections::BTreeMap::new();
    overrides.insert(
        "rust".to_owned(),
        "/nonexistent/terminator-test-rust-analyzer".to_owned(),
    );
    manager.set_server_overrides(&overrides);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("main.rs");
    assert!(manager.sync_doc(&path, Language::Rust, 1));
    manager.submit_text(SubmitTextInput {
        path: &path,
        language: Language::Rust,
        revision: 1,
        text: "fn main() {}",
    });
    assert!(manager.unavailable.contains_key("rust"));
    // Without a server there is nothing to open: frames must not ask
    // for another text clone.
    for _ in 0..3 {
        assert!(!manager.sync_doc(&path, Language::Rust, 1));
    }
}

#[test]
fn tracked_doc_reuses_its_root_without_walking_again() {
    let mut manager = LspManager::trusting();
    let mut overrides = std::collections::BTreeMap::new();
    overrides.insert(
        "rust".to_owned(),
        "/nonexistent/terminator-test-rust-analyzer".to_owned(),
    );
    manager.set_server_overrides(&overrides);
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
    let path = dir.path().join("src/main.rs");
    let submit = |manager: &mut LspManager, revision| {
        manager.submit_text(SubmitTextInput {
            path: &path,
            language: Language::Rust,
            revision,
            text: "fn main() {}",
        });
    };
    submit(&mut manager, 1);
    let first = manager.docs[&path].server.root.clone();
    // A new marker would change a fresh walk; the cached root must stay.
    std::fs::write(dir.path().join("Cargo.toml"), "[package]").expect("manifest");
    submit(&mut manager, 2);
    assert_eq!(manager.docs[&path].server.root, first);
}

#[test]
fn debounce_fires_without_further_edits() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/debounced.rs");
    tracked(&mut manager, &path);
    // Nothing new to send for the already-submitted revision.
    assert!(!manager.sync_doc(&path, Language::Rust, 1));
    // A fresh edit starts the delay...
    assert!(!manager.sync_doc(&path, Language::Rust, 2));
    // ...and frames with no further edits must not extend it:
    // backdated past the delay, the same revision submits.
    manager.docs.get_mut(&path).expect("doc").last_change = Instant::now()
        .checked_sub(SYNC_DEBOUNCE + Duration::from_secs(1))
        .expect("backdate");
    assert!(manager.sync_doc(&path, Language::Rust, 2));
}

/// Server startup and stdio must not need a Tokio runtime on the
/// calling thread: the GUI thread owns none, and spawning from it
/// panicked. Supervised startup only passes channels, so spawning a
/// (promptly exiting) server here must complete its lifecycle with
/// events, never a panic.
#[cfg(unix)]
#[test]
fn supervised_spawn_needs_no_caller_runtime() {
    assert!(
        tokio::runtime::Handle::try_current().is_err(),
        "regression needs a runtime-less thread"
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = eframe::egui::Context::default();
    let (tx, _rx) = std::sync::mpsc::channel::<crate::Update>();
    let paths = terminator_core::Paths::at(dir.path().to_owned());
    let (services, _owner) = crate::gui_services::Services::new(paths, ctx, tx).expect("services");
    let mut manager = LspManager::trusting();
    manager.set_services(services);
    let key = ServerKey {
        language: "rust",
        root: dir.path().to_owned(),
    };
    // /bin/true can exit before initialize is queued. Both an immediate
    // None and a later Down event are valid; neither needs a caller runtime.
    let _ = manager.spawn_supervised(&key, Path::new("/bin/true"));
    let start = Instant::now();
    while manager.servers.contains_key(&key) {
        manager.poll();
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "exited server is reaped"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    manager.poll();
    assert_eq!(
        manager.failures.get(key.language),
        Some(&1),
        "the exited server is recorded exactly once"
    );
}

/// A stopped server reads `shutdown`/`exit` before it is killed, and the
/// children it started (`cargo check` for rust-analyzer) end with it.
#[cfg(unix)]
#[test]
fn shutdown_reaches_the_server_and_ends_its_children() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("server.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nsleep 300 &\necho $! > child.pid\nexec cat > received.log\n",
    )
    .expect("script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let ctx = eframe::egui::Context::default();
    let (tx, _rx) = std::sync::mpsc::channel::<crate::Update>();
    let paths = terminator_core::Paths::at(dir.path().join("data"));
    let (services, _owner) = crate::gui_services::Services::new(paths, ctx, tx).expect("services");
    let mut manager = LspManager::trusting();
    manager.set_services(services);
    let key = ServerKey {
        language: "rust",
        root: dir.path().to_owned(),
    };
    manager
        .spawn_supervised(&key, &script)
        .expect("spawn accepted");
    let pid_file = dir.path().join("child.pid");
    let start = Instant::now();
    let child = loop {
        if let Some(pid) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
        {
            break pid;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "server starts");
        std::thread::sleep(Duration::from_millis(20));
    };
    manager.shutdown_server(&key);
    let start = Instant::now();
    while !terminator_core::signals::process_gone(child) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the server's child ends with it"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let received = std::fs::read_to_string(dir.path().join("received.log")).expect("log");
    assert!(received.contains("\"shutdown\""), "{received}");
    assert!(received.contains("\"exit\""), "{received}");
}

#[test]
fn server_resources_scope_by_root() {
    let first = ServerKey {
        language: "rust",
        root: PathBuf::from("/proj-a"),
    };
    let second = ServerKey {
        language: "rust",
        root: PathBuf::from("/proj-b"),
    };
    assert_ne!(server_resource(&first), server_resource(&second));
    assert_eq!(server_resource(&first), server_resource(&first.clone()));
}

/// Two projects, one language: the second server must admit
/// alongside the first. The supervisor runs a single active task
/// per key, so a language-only key parks the second spawn forever.
#[cfg(unix)]
#[test]
fn second_project_server_starts_alongside_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = eframe::egui::Context::default();
    let (tx, _rx) = std::sync::mpsc::channel::<crate::Update>();
    let paths = terminator_core::Paths::at(dir.path().to_owned());
    let (services, _owner) = crate::gui_services::Services::new(paths, ctx, tx).expect("services");
    let mut manager = LspManager::trusting();
    manager.set_services(services.clone());
    // `/bin/cat` stays alive on its piped stdin, so both actors are
    // long-lived: without root-scoped keys the second never admits.
    // (The supervisor's own processes actor is already admitted, so
    // the first server brings the count to two, the second to three.)
    let first = ServerKey {
        language: "rust",
        root: dir.path().join("proj-a"),
    };
    std::fs::create_dir_all(&first.root).expect("root");
    manager
        .spawn_supervised(&first, Path::new("/bin/cat"))
        .expect("spawn accepted");
    let start = Instant::now();
    while services.handle().diagnostics().actors < 2 {
        manager.poll();
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "first server admits"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let second = ServerKey {
        language: "rust",
        root: dir.path().join("proj-b"),
    };
    std::fs::create_dir_all(&second.root).expect("root");
    manager
        .spawn_supervised(&second, Path::new("/bin/cat"))
        .expect("spawn accepted");
    let start = Instant::now();
    while services.handle().diagnostics().actors < 3 {
        manager.poll();
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "second project's server admits alongside the first"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    manager.prune(&std::collections::HashSet::new());
    manager.poll();
}

/// Text submitted while the server starts must open at handshake
/// completion: `initialized` first, then the parked `didOpen`, with
/// no further submit needed.
#[test]
fn parked_text_opens_at_handshake_completion() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/pending.rs");
    tracked(&mut manager, &path);
    let key = manager.docs.get(&path).expect("doc").server.clone();
    let (inbox, mut outbox) = tokio::sync::mpsc::unbounded_channel();
    manager.servers.insert(
        key.clone(),
        Server {
            inbox,
            child: None,
            cancel: None,
            ids: L::IdGen::default(),
            pending: HashMap::new(),
            init_id: Some(7),
            capabilities: serde_json::Value::Null,
            ready: false,
        },
    );
    let doc = manager.docs.get_mut(&path).expect("doc");
    doc.opened = false;
    doc.version = 0;
    doc.pending_text = Some("fn main() {}".into());
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 7,
        "result": {"capabilities": {}},
    })
    .to_string();
    manager.on_body(&key, body.as_bytes());
    let doc = manager.docs.get(&path).expect("doc");
    assert!(doc.opened);
    assert!(doc.pending_text.is_none());
    assert!(manager.servers.get(&key).is_some_and(|server| server.ready));
    // Inbox traffic is framed for the wire: decode before parsing.
    let mut decoder = L::FrameDecoder::default();
    let framed = outbox.try_recv().expect("initialized");
    let bodies = decoder.feed(&framed);
    assert_eq!(bodies.len(), 1);
    let first: serde_json::Value = serde_json::from_slice(&bodies[0]).expect("json");
    assert_eq!(
        first.get("method").and_then(|m| m.as_str()),
        Some("initialized")
    );
    let framed = outbox.try_recv().expect("didOpen");
    let bodies = decoder.feed(&framed);
    assert_eq!(bodies.len(), 1);
    let second: serde_json::Value = serde_json::from_slice(&bodies[0]).expect("json");
    assert_eq!(
        second.get("method").and_then(|m| m.as_str()),
        Some("textDocument/didOpen")
    );
    let document = second
        .get("params")
        .and_then(|params| params.get("textDocument"))
        .expect("document");
    assert_eq!(
        document.get("text").and_then(|text| text.as_str()),
        Some("fn main() {}")
    );
    assert_eq!(document.get("version").and_then(|v| v.as_i64()), Some(1));
    assert!(outbox.try_recv().is_err());
}

fn tracked(manager: &mut LspManager, path: &Path) {
    let root = project_root(path, Language::Rust);
    manager.docs.insert(
        path.to_owned(),
        OpenDoc {
            uri: L::file_uri(path).expect("uri"),
            version: 1,
            server: ServerKey {
                language: "rust",
                root,
            },
            language_id: "rust",
            submitted: 1,
            observed: 1,
            last_change: Instant::now(),
            opened: true,
            pending_text: None,
        },
    );
}

#[test]
fn rename_response_is_preview_only_and_rejects_stale_buffer() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/rename.rs");
    tracked(&mut manager, &path);
    let key = manager.docs.get(&path).unwrap().server.clone();
    let (inbox, mut outbox) = tokio::sync::mpsc::unbounded_channel();
    manager.servers.insert(
        key.clone(),
        Server {
            inbox,
            child: None,
            cancel: None,
            ids: L::IdGen::default(),
            pending: HashMap::new(),
            init_id: None,
            capabilities: serde_json::Value::Null,
            ready: true,
        },
    );
    let at = L::Position {
        line: 0,
        character: 4,
    };
    manager.request_rename(&path, at, "bar").unwrap();
    let mut decoder = L::FrameDecoder::default();
    let body = decoder.feed(&outbox.try_recv().unwrap()).remove(0);
    let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(request["method"], "textDocument/rename");
    assert_eq!(request["params"]["newName"], "bar");
    let uri = L::file_uri(&path).unwrap().to_string();
    let response = serde_json::json!({
        "jsonrpc": "2.0", "id": request["id"],
        "result": { "changes": {
            (uri): [{
                "range": {
                    "start": {"line": 0, "character": 4},
                    "end": {"line": 0, "character": 7}
                },
                "newText": "bar"
            }]
        }}
    });
    manager.on_body(&key, response.to_string().as_bytes());
    let result = manager.take_rename().unwrap();
    assert_eq!(result.new_name, "bar");
    assert_eq!(result.edits.unwrap()[0].edits[0].new_text, "bar");

    manager.request_rename(&path, at, "baz").unwrap();
    manager.docs.get_mut(&path).unwrap().observed = 2;
    let body = decoder.feed(&outbox.try_recv().unwrap()).remove(0);
    let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let response = serde_json::json!({"jsonrpc": "2.0", "id": request["id"], "result": null});
    manager.on_body(&key, response.to_string().as_bytes());
    assert!(manager.take_rename().unwrap().edits.is_err());
}

#[test]
fn workspace_symbol_results_follow_the_latest_query() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/symbols.rs");
    tracked(&mut manager, &path);
    let key = manager.docs.get(&path).unwrap().server.clone();
    let (inbox, mut outbox) = tokio::sync::mpsc::unbounded_channel();
    manager.servers.insert(
        key.clone(),
        Server {
            inbox,
            child: None,
            cancel: None,
            ids: L::IdGen::default(),
            pending: HashMap::new(),
            init_id: None,
            capabilities: serde_json::Value::Null,
            ready: true,
        },
    );
    manager.request_scoped_symbols("old", None);
    assert!(manager.workspace_symbols_pending());
    let mut decoder = L::FrameDecoder::default();
    let request = decoder.feed(&outbox.try_recv().unwrap()).remove(0);
    let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
    assert_eq!(request["method"], "workspace/symbol");
    manager.request_scoped_symbols("new", None);
    let newer = decoder.feed(&outbox.try_recv().unwrap()).remove(0);
    let newer: serde_json::Value = serde_json::from_slice(&newer).unwrap();
    let location = serde_json::json!({
        "uri": L::file_uri(&path).unwrap().as_str(),
        "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 3}}
    });
    let old = serde_json::json!({
        "jsonrpc": "2.0", "id": request["id"],
        "result": [{"name": "old", "kind": 12, "location": location.clone()}]
    });
    manager.on_body(&key, old.to_string().as_bytes());
    assert_eq!(manager.workspace_symbols().len(), 0);
    let new = serde_json::json!({
        "jsonrpc": "2.0", "id": newer["id"],
        "result": [{"name": "new", "kind": 12, "location": location}]
    });
    manager.on_body(&key, new.to_string().as_bytes());
    assert_eq!(manager.workspace_symbols()[0].name, "new");
    assert!(!manager.workspace_symbols_pending());
}

#[test]
fn diagnostics_route_to_tracked_docs_only() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/routed.rs");
    tracked(&mut manager, &path);
    let key = ServerKey {
        language: "rust",
        root: project_root(&path, Language::Rust),
    };
    let params = serde_json::json!({
        "uri": L::file_uri(&path).unwrap().as_str(),
        "diagnostics": [{
            "range": {"start": {"line": 0, "character": 0},
                      "end": {"line": 0, "character": 1}},
            "severity": 1,
            "message": "boom",
        }],
    });
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": params,
    })
    .to_string();
    manager.on_body(&key, body.as_bytes());
    assert_eq!(manager.problems_for(&path).len(), 1);
    // Unknown files never accumulate state.
    let unknown = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": L::file_uri(&crate::test_path("/tmp/ghost.rs")).unwrap().as_str(), "diagnostics": []},
    })
    .to_string();
    manager.on_body(&key, unknown.as_bytes());
    assert_eq!(
        manager
            .problems_for(&crate::test_path("/tmp/ghost.rs"))
            .len(),
        0
    );
}

#[test]
fn prune_closes_docs_and_clears_state() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/gone.rs");
    tracked(&mut manager, &path);
    manager.diagnostics.insert(
        path.clone(),
        vec![L::Diagnostic {
            range: L::Range {
                start: L::Position {
                    line: 0,
                    character: 0,
                },
                end: L::Position {
                    line: 0,
                    character: 1,
                },
            },
            severity: None,
            message: "x".into(),
        }],
    );
    manager.prune(&std::collections::HashSet::new());
    assert_eq!(manager.problems_for(&path).len(), 0);
    assert_eq!(manager.row_marks(&path).len(), 0);
}

/// Fake ready server so symbol requests have an inbox to land in.
fn ready_server(
    manager: &mut LspManager,
    path: &Path,
) -> (ServerKey, tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>) {
    let key = manager.docs.get(path).expect("doc").server.clone();
    let outbox = ready_key(manager, &key);
    (key, outbox)
}

/// Fake ready server for `key`; its outbox receives what it is sent.
pub(super) fn ready_key(
    manager: &mut LspManager,
    key: &ServerKey,
) -> tokio::sync::mpsc::UnboundedReceiver<Vec<u8>> {
    let (inbox, outbox) = tokio::sync::mpsc::unbounded_channel();
    manager.servers.insert(
        key.clone(),
        Server {
            inbox,
            child: None,
            cancel: None,
            ids: L::IdGen::default(),
            pending: HashMap::new(),
            init_id: None,
            capabilities: serde_json::Value::Null,
            ready: true,
        },
    );
    outbox
}

#[test]
fn a_late_definition_answer_does_not_jump() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/goto.rs");
    tracked(&mut manager, &path);
    let (key, _sent) = ready_server(&mut manager, &path);
    let at = L::Position {
        line: 0,
        character: 1,
    };
    let uri = L::file_uri(&path).expect("uri").to_string();
    let target = serde_json::json!({"uri": uri, "range": {
        "start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 1}}});
    let newest = |manager: &LspManager| {
        *manager.servers[&key]
            .pending
            .keys()
            .max()
            .expect("pending goto")
    };
    let answer = |manager: &mut LspManager, id| {
        manager.on_response(OnResponseInput {
            key: &key,
            id: L::RequestId::Number(id),
            result: Some(target.clone()),
            error: None,
        });
    };
    manager.request_definition(&path, at);
    let first = newest(&manager);
    manager.request_definition(&path, at);
    let second = newest(&manager);
    answer(&mut manager, first);
    assert!(manager.take_goto().is_none(), "a newer goto was asked");
    answer(&mut manager, second);
    assert!(manager.take_goto().is_some());
    manager.request_definition(&path, at);
    let third = newest(&manager);
    manager.docs.get_mut(&path).expect("doc").observed = 2;
    answer(&mut manager, third);
    assert!(manager.take_goto().is_none(), "the text changed");
}

#[test]
fn a_server_silent_on_initialize_is_stopped_and_shown_failed() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/silent.rs");
    tracked(&mut manager, &path);
    let (key, _sent) = ready_server(&mut manager, &path);
    let server = manager.servers.get_mut(&key).expect("server");
    server.ready = false;
    server.init_id = Some(1);
    manager.init_started.insert(key.clone(), Instant::now());
    manager.poll();
    assert!(
        manager.servers.contains_key(&key),
        "still within the timeout"
    );
    assert!(
        manager
            .server_status(&path)
            .is_some_and(|note| note.starts_with("Starting"))
    );
    let late = Instant::now()
        .checked_sub(INIT_TIMEOUT + Duration::from_secs(1))
        .expect("backdate");
    manager.init_started.insert(key.clone(), late);
    manager.poll();
    assert!(!manager.servers.contains_key(&key));
    let note = manager.server_status(&path).expect("failed note");
    assert!(note.contains("did not answer"), "{note}");
}

#[test]
fn a_crashed_server_fails_its_pending_rename_and_hierarchy() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/crash.rs");
    tracked(&mut manager, &path);
    let (key, _sent) = ready_server(&mut manager, &path);
    let server = manager.servers.get_mut(&key).expect("server");
    server.pending.insert(
        1,
        Pending::Rename {
            path: path.clone(),
            new_name: "bar".into(),
            revision: 1,
        },
    );
    server.pending.insert(
        2,
        Pending::Hierarchy {
            generation: 5,
            node: None,
        },
    );
    manager.on_server_down(&key);
    let rename = manager.take_rename().expect("rename settles");
    assert!(
        rename
            .edits
            .as_ref()
            .is_err_and(|error| error.contains("stopped")),
        "{:?}",
        rename.edits.as_ref().err()
    );
    assert!(matches!(
        manager.hierarchy_answers.as_slice(),
        [HierarchyAnswer::Roots { generation: 5, items }] if items.is_empty()
    ));
}

#[test]
fn empty_outline_retries_on_a_delay_instead_of_caching_forever() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/outline.rs");
    tracked(&mut manager, &path);
    let (key, mut sent) = ready_server(&mut manager, &path);

    manager.request_symbols(&path);
    assert!(sent.try_recv().is_ok(), "first request goes out");
    let id = manager
        .servers
        .get(&key)
        .expect("server")
        .pending
        .keys()
        .copied()
        .next()
        .expect("pending symbols");
    manager.on_response(OnResponseInput {
        key: &key,
        id: L::RequestId::Number(id),
        result: Some(serde_json::json!([])),
        error: None,
    });
    assert_eq!(manager.symbols_for(&path).len(), 0);

    // Immediately after an empty answer the gate holds...
    manager.request_symbols(&path);
    assert!(sent.try_recv().is_err(), "no per-frame spam while indexing");
    // ...and releases once the delay passed.
    manager.symbols_retry.insert(
        path.clone(),
        Instant::now().checked_sub(SYMBOLS_RETRY).expect("backdate"),
    );
    manager.request_symbols(&path);
    assert!(sent.try_recv().is_ok(), "indexing retry asks again");
}

#[test]
fn restart_clears_unavailable_and_reopens_documents() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/retry.rs");
    tracked(&mut manager, &path);
    let _ = ready_server(&mut manager, &path);
    manager
        .unavailable
        .insert("rust", "No language server".into());
    manager.failures.insert("rust", MAX_CRASHES);

    manager.restart(&path);

    assert_eq!(manager.unavailable.len(), 0);
    assert_eq!(manager.failures.len(), 0);
    assert!(!manager.docs.get(&path).expect("doc").opened);
}

#[test]
fn failed_initialize_reports_the_server_message() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/app.ts");
    tracked(&mut manager, &path);
    let (key, _sent) = ready_server(&mut manager, &path);
    manager.servers.get_mut(&key).expect("server").init_id = Some(7);

    manager.on_response(OnResponseInput {
        key: &key,
        id: L::RequestId::Number(7),
        result: None,
        error: Some(L::ResponseError {
            code: -32603,
            message: "Could not find a valid TypeScript installation.".into(),
        }),
    });

    let note = manager.server_note(&path).expect("note");
    assert!(note.contains("Could not find a valid TypeScript"), "{note}");
    assert!(!manager.servers.contains_key(&key));
}

#[test]
fn saved_server_path_restarts_only_that_language() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/live.rs");
    tracked(&mut manager, &path);
    let (key, _sent) = ready_server(&mut manager, &path);
    let mut overrides = std::collections::BTreeMap::new();
    overrides.insert("rust".to_owned(), " /opt/rust-analyzer ".to_owned());

    manager.set_server_overrides(&overrides);

    assert!(!manager.servers.contains_key(&key), "rust server restarts");
    assert!(!manager.docs.get(&path).expect("doc").opened);
    assert_eq!(
        manager.overrides.get("rust").map(String::as_str),
        Some("/opt/rust-analyzer"),
        "path is trimmed"
    );

    // Unrelated settings saves leave the live server alone.
    let (key, _sent) = ready_server(&mut manager, &path);
    manager.set_server_overrides(&overrides);
    assert!(manager.servers.contains_key(&key));
}

#[test]
fn inlay_hints_need_the_capability_and_an_empty_answer_holds_until_refresh() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/inlay.rs");
    tracked(&mut manager, &path);
    let (key, mut sent) = ready_server(&mut manager, &path);
    manager.request_inlay_hints(&path, 5);
    assert!(sent.try_recv().is_err(), "no capability, no request");

    manager.servers.get_mut(&key).expect("server").capabilities =
        serde_json::json!({ "inlayHintProvider": true });
    manager.request_inlay_hints(&path, 5);
    assert!(sent.try_recv().is_ok(), "first request goes out");
    let id = *manager.servers[&key]
        .pending
        .keys()
        .next()
        .expect("pending");
    manager.on_response(OnResponseInput {
        key: &key,
        id: L::RequestId::Number(id),
        result: Some(serde_json::json!([])),
        error: None,
    });
    let backdate = Instant::now()
        .checked_sub(SYMBOLS_RETRY + Duration::from_secs(1))
        .expect("backdate");
    // Even after the retry pause, the unchanged document is not asked again.
    if let Some(at) = manager.inlay_retry.get_mut(&path) {
        *at = backdate;
    }
    manager.request_inlay_hints(&path, 5);
    assert!(sent.try_recv().is_err(), "an empty answer holds");

    // The server's refresh request asks again.
    let refresh = serde_json::json!({
        "jsonrpc": "2.0", "id": 99, "method": "workspace/inlayHint/refresh",
    });
    manager.on_body(&key, refresh.to_string().as_bytes());
    assert!(sent.try_recv().is_ok(), "refresh is answered");
    manager.request_inlay_hints(&path, 5);
    assert!(sent.try_recv().is_ok(), "refresh asks again");
}

#[test]
fn gated_requests_are_not_sent_without_the_server_capability() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/gated.rs");
    tracked(&mut manager, &path);
    let (key, mut sent) = ready_server(&mut manager, &path);
    let at = L::Position {
        line: 0,
        character: 0,
    };
    let range = L::Range { start: at, end: at };
    assert!(
        manager
            .request_locate(&path, at, L::Locate::Implementation)
            .is_err()
    );
    assert!(!manager.request_document_highlight(&path, 1, at));
    assert!(!manager.request_range_format(&path, 1, range));
    assert!(!manager.request_on_type_format(&path, 1, (at, '}')));
    assert!(
        sent.try_recv().is_err(),
        "nothing sent without capabilities"
    );

    manager.servers.get_mut(&key).expect("server").capabilities = serde_json::json!({
        "implementationProvider": true,
        "documentHighlightProvider": true,
        "documentRangeFormattingProvider": true,
        "documentOnTypeFormattingProvider": { "firstTriggerCharacter": "}" },
    });
    assert!(
        manager
            .request_locate(&path, at, L::Locate::Implementation)
            .is_ok()
    );
    assert!(manager.request_document_highlight(&path, 1, at));
    // The same caret and revision is asked once.
    assert!(!manager.request_document_highlight(&path, 1, at));
    // Text the server does not hold yet is never asked about.
    assert!(!manager.request_document_highlight(&path, 2, at));
    assert!(manager.request_range_format(&path, 1, range));
    assert!(!manager.request_on_type_format(&path, 1, (at, ';')));
    assert!(manager.request_on_type_format(&path, 1, (at, '}')));
    let methods: Vec<String> = std::iter::from_fn(|| sent.try_recv().ok())
        .filter_map(|bytes| {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let body = text.split("\r\n\r\n").nth(1)?.to_owned();
            let value: serde_json::Value = serde_json::from_str(&body).ok()?;
            value.get("method")?.as_str().map(str::to_owned)
        })
        .collect();
    assert_eq!(
        methods,
        [
            "textDocument/implementation",
            "textDocument/documentHighlight",
            "textDocument/rangeFormatting",
            "textDocument/onTypeFormatting",
        ]
    );
}

#[test]
fn document_highlight_answers_apply_to_their_revision_only() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/highlight.rs");
    tracked(&mut manager, &path);
    let (key, _sent) = ready_server(&mut manager, &path);
    manager.servers.get_mut(&key).expect("server").capabilities =
        serde_json::json!({ "documentHighlightProvider": true });
    let at = L::Position {
        line: 0,
        character: 1,
    };
    assert!(manager.request_document_highlight(&path, 1, at));
    let id = manager.servers[&key]
        .pending
        .keys()
        .copied()
        .next()
        .expect("pending");
    manager.on_response(OnResponseInput {
        key: &key,
        id: L::RequestId::Number(id),
        result: Some(serde_json::json!([
            { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } } },
        ])),
        error: None,
    });
    assert_eq!(
        manager.document_highlights(&path, 1).map(|r| r.len()),
        Some(1)
    );
    assert!(manager.document_highlights(&path, 2).is_none());
}

#[test]
fn submitted_revision_names_the_text_the_server_last_saw() {
    let mut manager = LspManager::trusting();
    let path = crate::test_path("/tmp/synced.rs");
    assert_eq!(manager.submitted_revision(&path), None);
    tracked(&mut manager, &path);
    // Workspace edits without a version apply only at this revision.
    assert_eq!(manager.submitted_revision(&path), Some(1));
}
