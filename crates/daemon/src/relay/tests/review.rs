//! Read-only project review (`remote-review-v1`): permissions, bounds and
//! every local operation through the real relay request path.
use super::terminal::{Msg, response, rig};
use crate::server::{Shared, relock};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{DaemonMessage, PhoneOp, Response};
use terminator_relay_proto::review::{Payload, Scope as ReviewScope};
use terminator_relay_proto::session::MAX_PLAINTEXT;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    git(root, &["branch", "-m", "main"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["config", "user.name", "Fixture"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "one\ntwo\nthree\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["checkout", "-qb", "feature"]);
    std::fs::write(root.join("src/lib.rs"), "one\nTWO\nthree\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "change lib (#12)"]);
    git(
        root,
        &["remote", "add", "origin", "https://github.com/acme/app.git"],
    );
    std::fs::write(root.join("src/lib.rs"), "one\nTWO\nthree\nfour\n").unwrap();
    std::fs::write(root.join("new.txt"), "hello\nworld\n").unwrap();
    std::fs::write(root.join("staged.txt"), "staged\n").unwrap();
    git(root, &["add", "staged.txt"]);
    dir
}

fn review_response(msgs: &[Msg]) -> &Response {
    response(msgs)
}

fn payload(msgs: &[Msg]) -> &Payload {
    review_response(msgs)
        .review
        .as_deref()
        .expect("review payload")
}

fn ask_review(r: &mut crate::relay::tests::terminal::Rig, op: PhoneOp) -> Vec<Msg> {
    let debug = format!("{op:?}");
    let mut msgs = r.ask(op);
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(5))
        .unwrap();
    while !msgs
        .iter()
        .any(|m| matches!(m, Msg::Json(DaemonMessage::Response(_))))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "review worker timed out: {debug} msgs={}",
            msgs.len()
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
        msgs.extend(r.tick(0));
    }
    msgs
}

fn register(r: &mut crate::relay::tests::terminal::Rig, repo: &Path) {
    let mut state = relock(&r.f.shared.state);
    if let Some(project) = state.projects.iter_mut().find(|project| project.id == "p1") {
        project.name = "Fixture".into();
        project.path = repo.to_path_buf();
    } else {
        state.projects.push(terminator_core::Project {
            id: "p1".into(),
            name: "Fixture".into(),
            path: repo.to_path_buf(),
            layout: serde_json::Value::Null,
        });
    }
}

fn worker_job(
    shared: &Arc<Shared>,
    device: &str,
    id: u64,
    op: PhoneOp,
) -> crate::relay::review::worker::Job {
    let now = crate::relay::now_ms();
    crate::relay::review::worker::Job {
        shared: Arc::downgrade(shared),
        peer: [0; 16],
        device: device.into(),
        h: vec![1, 2, 3],
        include_text: false,
        terminal: true,
        cross_generation: false,
        room: "room".into(),
        now_ms: now,
        deadline_ms: crate::relay::review::worker::deadline_from(now),
        id,
        op,
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

#[test]
fn review_holds_no_hub_mutex_while_running() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let shared = Arc::clone(&r.f.shared);
    let guard = relock(&shared.remote_relay.hub);
    r.ask(PhoneOp::ReviewSummary {
        project: "p1".into(),
    });
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(5))
        .unwrap();
    let mut done = None;
    while std::time::Instant::now() < deadline {
        if let Some(item) = shared.remote_relay.review.take_done().into_iter().next() {
            done = Some(item);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let item = done.expect("review blocked on the hub mutex");
    assert!(item.response.ok, "{:?}", item.response);
    drop(guard);
}

#[test]
fn review_needs_terminal_access_and_view_scope() {
    let mut r = rig(Scope::Control, false);
    let op = PhoneOp::ReviewSummary {
        project: "p1".into(),
    };
    assert_eq!(
        review_response(&ask_review(&mut r, op.clone()))
            .error
            .as_deref(),
        Some("forbidden")
    );
    assert!(
        r.f.shared
            .remote_relay
            .status()
            .activity
            .iter()
            .any(|entry| entry.event == "refused" && entry.detail == "forbidden"),
        "refused review was not audited"
    );
    let list = r.ask(PhoneOp::List);
    assert!(
        !review_response(&list)
            .capabilities
            .as_ref()
            .unwrap()
            .iter()
            .any(|c| c == "remote-review-v1")
    );
    let mut notices = rig(Scope::Notices, true);
    assert_eq!(
        review_response(&ask_review(&mut notices, op.clone()))
            .error
            .as_deref(),
        Some("forbidden")
    );
    let list = notices.ask(PhoneOp::List);
    assert!(
        review_response(&list)
            .capabilities
            .as_ref()
            .unwrap()
            .iter()
            .any(|c| c == "remote-review-v1")
    );
    assert_eq!(
        review_response(&ask_review(&mut notices, op))
            .error
            .as_deref(),
        Some("forbidden")
    );
}

#[test]
fn view_scope_reviews_a_local_project_read_only() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let summary = ask_review(
        &mut r,
        PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
    );
    let Payload::Summary { summary } = payload(&summary) else {
        panic!("summary");
    };
    assert_eq!(summary.branch, "feature");
    assert_eq!(summary.unstaged, 2);
    assert_eq!(summary.staged, 1);
    assert_eq!(summary.branch_changes, 1);
    assert_eq!(summary.base.as_deref().map(str::len), Some(8));
    assert!(
        summary
            .chips
            .iter()
            .any(|chip| chip.kind == "issue" && chip.number == Some(12)),
        "{:?}",
        summary.chips
    );

    let unstaged = ask_review(
        &mut r,
        PhoneOp::ReviewChanges {
            project: "p1".into(),
            scope: ReviewScope::Unstaged,
        },
    );
    let Payload::Changes { changes, .. } = payload(&unstaged) else {
        panic!("changes");
    };
    assert!(
        changes
            .iter()
            .any(|c| c.path == "new.txt" && c.status == "??")
    );
    assert!(changes.iter().any(|c| c.path == "src/lib.rs"));

    let staged = ask_review(
        &mut r,
        PhoneOp::ReviewChanges {
            project: "p1".into(),
            scope: ReviewScope::Staged,
        },
    );
    let Payload::Changes { changes, .. } = payload(&staged) else {
        panic!("staged");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "staged.txt");

    let branch = ask_review(
        &mut r,
        PhoneOp::ReviewChanges {
            project: "p1".into(),
            scope: ReviewScope::Branch,
        },
    );
    let Payload::Changes { changes, .. } = payload(&branch) else {
        panic!("branch");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "src/lib.rs");

    let diff = ask_review(
        &mut r,
        PhoneOp::ReviewDiff {
            project: "p1".into(),
            path: "src/lib.rs".into(),
            scope: ReviewScope::Unstaged,
        },
    );
    let Payload::Diff { unified, added, .. } = payload(&diff) else {
        panic!("diff");
    };
    assert!(unified.contains("+four"), "{unified}");
    assert!(*added >= 1);

    let new_diff = ask_review(
        &mut r,
        PhoneOp::ReviewDiff {
            project: "p1".into(),
            path: "new.txt".into(),
            scope: ReviewScope::Unstaged,
        },
    );
    let Payload::Diff { unified, .. } = payload(&new_diff) else {
        panic!("untracked diff");
    };
    assert!(
        unified.contains("+hello") && unified.contains("+world"),
        "{unified}"
    );

    let branch_diff = ask_review(
        &mut r,
        PhoneOp::ReviewDiff {
            project: "p1".into(),
            path: "src/lib.rs".into(),
            scope: ReviewScope::Branch,
        },
    );
    let Payload::Diff { unified, .. } = payload(&branch_diff) else {
        panic!("branch diff");
    };
    assert!(unified.contains("+TWO"), "{unified}");
    assert!(!unified.contains("+four"));
}

#[test]
fn view_scope_reviews_files_history_blame_and_commits() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let summary = ask_review(
        &mut r,
        PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
    );
    assert!(response(&summary).ok);

    let tree = ask_review(
        &mut r,
        PhoneOp::ReviewTree {
            project: "p1".into(),
            path: String::new(),
        },
    );
    let Payload::Tree { entries, .. } = payload(&tree) else {
        panic!("tree");
    };
    assert!(entries.iter().any(|e| e.name == "src" && e.directory));
    assert!(entries.iter().any(|e| e.name == "new.txt" && !e.directory));
    assert!(!entries.iter().any(|e| e.name == ".git"));

    let search = ask_review(
        &mut r,
        PhoneOp::ReviewSearch {
            project: "p1".into(),
            query: "lib".into(),
        },
    );
    let Payload::Search { paths, .. } = payload(&search) else {
        panic!("search");
    };
    assert_eq!(paths, &vec!["src/lib.rs".to_owned()]);

    let preview = ask_review(
        &mut r,
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: "src/lib.rs".into(),
        },
    );
    let Payload::Preview { preview } = payload(&preview) else {
        panic!("preview");
    };
    assert!(preview.text.contains("four"));
    assert!(!preview.binary && !preview.truncated);

    let absolute = dir.path().join("src/lib.rs");
    let absolute = ask_review(
        &mut r,
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: absolute.to_string_lossy().into_owned(),
        },
    );
    let Payload::Preview { preview } = payload(&absolute) else {
        panic!("absolute preview");
    };
    assert_eq!(preview.path, "src/lib.rs");
    assert!(preview.text.contains("four"));

    let big = "x".repeat(30 * 1024);
    std::fs::write(dir.path().join("big.txt"), &big).unwrap();
    let truncated = ask_review(
        &mut r,
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: "big.txt".into(),
        },
    );
    let Payload::Preview { preview } = payload(&truncated) else {
        panic!("truncated preview");
    };
    assert!(preview.truncated && preview.text.len() <= 24 * 1024);

    let history = ask_review(
        &mut r,
        PhoneOp::ReviewHistory {
            project: "p1".into(),
            path: "src/lib.rs".into(),
        },
    );
    let Payload::History { commits, .. } = payload(&history) else {
        panic!("history");
    };
    assert!(commits.iter().any(|c| c.subject == "change lib (#12)"));

    let blame = ask_review(
        &mut r,
        PhoneOp::ReviewBlame {
            project: "p1".into(),
            path: "src/lib.rs".into(),
        },
    );
    let Payload::Blame { lines, .. } = payload(&blame) else {
        panic!("blame");
    };
    assert!(
        lines
            .iter()
            .any(|line| line.text == "four" && line.uncommitted)
    );
    assert!(
        lines
            .iter()
            .any(|line| line.text == "TWO" && !line.uncommitted)
    );

    let hash = commits[0].hash.clone();
    let commit = ask_review(
        &mut r,
        PhoneOp::ReviewCommit {
            project: "p1".into(),
            hash,
        },
    );
    let Payload::Commit { commit } = payload(&commit) else {
        panic!("commit");
    };
    assert_eq!(commit.subject, "change lib (#12)");
    assert!(commit.files.iter().any(|file| file.path == "src/lib.rs"));
    assert!(commit.unified.contains("+TWO"), "{}", commit.unified);
    assert!(commit.chips.iter().any(|chip| chip.number == Some(12)));

    // No operation wrote to the index: staged.txt is still staged and
    // src/lib.rs is still modified.
    assert_eq!(
        git(dir.path(), &["diff", "--cached", "--name-only"]),
        "staged.txt"
    );
    assert_eq!(git(dir.path(), &["diff", "--name-only"]), "src/lib.rs");
    assert!(r.f.typed().is_empty(), "review never types into a terminal");
}

#[test]
fn review_reports_bad_paths_missing_projects_and_ssh_limits() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let missing = ask_review(
        &mut r,
        PhoneOp::ReviewSummary {
            project: "nope".into(),
        },
    );
    assert_eq!(
        review_response(&missing).error.as_deref(),
        Some("not_found")
    );
    let bad = ask_review(
        &mut r,
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: "missing.txt".into(),
        },
    );
    assert_eq!(review_response(&bad).error.as_deref(), Some("failed"));
    let outside_abs = ask_review(
        &mut r,
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: "/etc/hosts".into(),
        },
    );
    assert_eq!(
        review_response(&outside_abs).error.as_deref(),
        Some("failed")
    );
    r.send_plain(
        br#"{"id":9,"op":"review_diff","project":"p1","path":"../secret","scope":"unstaged"}"#,
    );
    let outside = r.take();
    assert_eq!(review_response(&outside).error.as_deref(), Some("invalid"));
    let remote = terminator_core::remote::RemoteProject {
        id: "r1".into(),
        name: "Remote".into(),
        ssh: terminator_core::ssh::SshOptions {
            host: "host.invalid".into(),
            ..terminator_core::ssh::SshOptions::default()
        },
        root: "/srv/app".into(),
        layout: serde_json::Value::Null,
        group: None,
        forwards: Vec::new(),
        last_connected: 0,
        command_timeout_seconds: None,
        mosh: false,
        shell_command: None,
        mosh_command: None,
        apps_command: None,
    };
    relock(&r.f.shared.state).remote_projects.push(remote);
    let unsupported = ask_review(
        &mut r,
        PhoneOp::ReviewSummary {
            project: "r1".into(),
        },
    );
    assert_eq!(
        review_response(&unsupported).error.as_deref(),
        Some("unsupported")
    );
    assert!(
        !r.f.shared
            .remote_relay
            .status()
            .activity
            .iter()
            .any(|entry| entry.event == "refused"),
        "ordinary review errors must not be recorded as refused"
    );
}

#[test]
fn cross_generation_access_refusals_use_the_right_message() {
    let dir = repo();
    let mut r = rig(Scope::Notices, true);
    register(&mut r, dir.path());
    let mut job = worker_job(
        &r.f.shared,
        &r.device,
        601,
        PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
    );
    job.cross_generation = true;
    let forbidden = crate::relay::review::worker::execute_for(&r.f.shared, &job);
    assert_eq!(forbidden.error.as_deref(), Some("forbidden"));
    assert_eq!(
        forbidden.message.as_deref(),
        Some("Review is not allowed on the computer.")
    );
    job.id = 602;
    job.device = "gone".into();
    let missing = crate::relay::review::worker::execute_for(&r.f.shared, &job);
    assert_eq!(missing.error.as_deref(), Some("not_found"));
    assert_eq!(
        missing.message.as_deref(),
        Some("The paired device is gone.")
    );
}

#[test]
fn a_full_review_queue_is_refused_and_audited() {
    let dir = repo();
    for index in 0..400 {
        std::fs::write(dir.path().join(format!("many-{index}.txt")), "x").unwrap();
    }
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let mut error = None;
    let mut accepted = 0usize;
    for id in 1..=12u64 {
        let job = worker_job(
            &r.f.shared,
            &r.device,
            id,
            PhoneOp::ReviewSummary {
                project: "p1".into(),
            },
        );
        let now = crate::relay::now_ms();
        match r.f.shared.remote_relay.review.submit(job, now) {
            Ok(()) => accepted = accepted.saturating_add(1),
            Err(code) => {
                error = Some(code);
                break;
            }
        }
    }
    assert_eq!(error, Some("limit"), "queue did not fill");
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(5))
        .unwrap();
    let mut done = 0usize;
    while done < accepted && std::time::Instant::now() < deadline {
        done = done.saturating_add(r.f.shared.remote_relay.review.take_done().len());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(done, accepted);
    assert!(
        r.f.shared
            .remote_relay
            .status()
            .activity
            .iter()
            .any(|entry| entry.event == "refused" && entry.detail == "limit"),
        "queue-full review was not audited"
    );
}

#[test]
fn git_meta_paths_are_refused_for_every_path_operation() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let absolute_git = dir.path().join(".git/HEAD").to_string_lossy().into_owned();
    let ops = vec![
        PhoneOp::ReviewTree {
            project: "p1".into(),
            path: ".git".into(),
        },
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: ".git/HEAD".into(),
        },
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: absolute_git.clone(),
        },
        PhoneOp::ReviewDiff {
            project: "p1".into(),
            path: ".git/HEAD".into(),
            scope: ReviewScope::Unstaged,
        },
        PhoneOp::ReviewHistory {
            project: "p1".into(),
            path: ".git/HEAD".into(),
        },
        PhoneOp::ReviewBlame {
            project: "p1".into(),
            path: ".git/HEAD".into(),
        },
    ];
    for op in ops {
        let msgs = ask_review(&mut r, op);
        assert_eq!(
            review_response(&msgs).error.as_deref(),
            Some("failed"),
            "not refused"
        );
        let message = review_response(&msgs).message.as_deref().unwrap_or("");
        assert!(message.contains(".git"), "{message}");
    }
}

#[test]
fn review_jobs_are_queued_and_rate_limited_per_device() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let first = r.ask(PhoneOp::ReviewSummary {
        project: "p1".into(),
    });
    assert!(
        first
            .iter()
            .all(|m| !matches!(m, Msg::Json(DaemonMessage::Response(_)))),
        "review must answer off the relay thread"
    );
    let mut waited = first;
    let deadline = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(5))
        .unwrap();
    while !waited
        .iter()
        .any(|m| matches!(m, Msg::Json(DaemonMessage::Response(_))))
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
        waited.extend(r.tick(0));
    }
    assert!(review_response(&waited).ok);

    let mut limited = rig(Scope::View, true);
    register(&mut limited, dir.path());
    for _ in 0..crate::relay::review::worker::REVIEWS_PER_MINUTE {
        let msgs = ask_review(
            &mut limited,
            PhoneOp::ReviewSummary {
                project: "nope".into(),
            },
        );
        assert_eq!(review_response(&msgs).error.as_deref(), Some("not_found"));
    }
    let msgs = ask_review(
        &mut limited,
        PhoneOp::ReviewSummary {
            project: "nope".into(),
        },
    );
    assert_eq!(review_response(&msgs).error.as_deref(), Some("limit"));
    assert!(
        limited
            .f
            .shared
            .remote_relay
            .status()
            .activity
            .iter()
            .any(|entry| entry.event == "refused" && entry.detail == "limit"),
        "rate-limited review was not audited"
    );
}

#[test]
fn unauthorized_review_is_refused_before_the_rate_limit_and_queue() {
    let dir = repo();
    let mut r = rig(Scope::Notices, true);
    register(&mut r, dir.path());
    for _ in 0..(crate::relay::review::worker::REVIEWS_PER_MINUTE + 2) {
        let msgs = ask_review(
            &mut r,
            PhoneOp::ReviewSummary {
                project: "p1".into(),
            },
        );
        assert_eq!(review_response(&msgs).error.as_deref(), Some("forbidden"));
    }
    relock(&r.f.shared.remote_relay.store)
        .set_scope(&r.device, Scope::View)
        .unwrap();
    let msgs = ask_review(
        &mut r,
        PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
    );
    assert!(
        review_response(&msgs).ok,
        "authorized request was rate limited"
    );

    let mut off = rig(Scope::View, false);
    register(&mut off, dir.path());
    for _ in 0..(crate::relay::review::worker::REVIEWS_PER_MINUTE + 2) {
        let msgs = ask_review(
            &mut off,
            PhoneOp::ReviewSummary {
                project: "p1".into(),
            },
        );
        assert_eq!(review_response(&msgs).error.as_deref(), Some("forbidden"));
    }
    relock(&off.f.shared.state).settings.remote_relay.terminal = true;
    let msgs = ask_review(
        &mut off,
        PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
    );
    assert!(
        review_response(&msgs).ok,
        "switch off filled the rate limit"
    );
}

#[test]
fn review_worker_reads_the_current_switch_before_running() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let now = crate::relay::now_ms();
    let job = crate::relay::review::worker::Job {
        shared: Arc::downgrade(&r.f.shared),
        peer: [0; 16],
        device: r.device.clone(),
        h: Vec::new(),
        include_text: false,
        terminal: true,
        cross_generation: false,
        room: "room".into(),
        now_ms: now,
        deadline_ms: crate::relay::review::worker::deadline_from(now),
        id: 501,
        op: PhoneOp::ReviewSummary {
            project: "p1".into(),
        },
        cancel: Arc::new(AtomicBool::new(false)),
    };
    relock(&r.f.shared.state).settings.remote_relay.terminal = false;
    let denied = crate::relay::review::worker::execute_for(&r.f.shared, &job);
    assert_eq!(denied.error.as_deref(), Some("forbidden"));
    assert!(denied.review.is_none());
    relock(&r.f.shared.state).settings.remote_relay.enabled = false;
    relock(&r.f.shared.state).settings.remote_relay.terminal = true;
    let relay_off = crate::relay::review::worker::execute_for(&r.f.shared, &job);
    assert_eq!(relay_off.error.as_deref(), Some("forbidden"));
    relock(&r.f.shared.state).settings.remote_relay.enabled = true;
    let allowed = crate::relay::review::worker::execute_for(&r.f.shared, &job);
    assert!(allowed.ok, "{allowed:?}");
    assert!(allowed.review.is_some());
}

#[test]
fn review_tree_answer_fits_one_relay_frame() {
    let dir = repo();
    let long = "x".repeat(190);
    for index in 0..240 {
        let name = format!("f{index:03}-{long}.txt");
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let tree = ask_review(
        &mut r,
        PhoneOp::ReviewTree {
            project: "p1".into(),
            path: String::new(),
        },
    );
    let response = review_response(&tree);
    let encoded = serde_json::to_vec(&DaemonMessage::Response(response.clone())).unwrap();
    assert!(
        encoded.len() <= MAX_PLAINTEXT,
        "response {} > {MAX_PLAINTEXT}",
        encoded.len()
    );
    let Payload::Tree {
        entries, truncated, ..
    } = payload(&tree)
    else {
        panic!("tree");
    };
    assert!(*truncated);
    assert!(entries.len() < 240);
    for entry in entries {
        assert!(entry.path.len() <= terminator_relay_proto::review::MAX_RESULT_PATH);
    }
}

#[test]
fn notice_items_carry_the_project_id_only_with_terminal_access() {
    let mut r = rig(Scope::View, true);
    let list = r.ask(PhoneOp::List);
    let item = &review_response(&list).items.as_ref().unwrap()[0];
    assert_eq!(item.project_id.as_deref(), Some("p1"));
    let mut notices = rig(Scope::View, false);
    let list = notices.ask(PhoneOp::List);
    let item = &review_response(&list).items.as_ref().unwrap()[0];
    assert!(item.project_id.is_none());
}

#[test]
fn review_never_exposes_private_ignored_or_symlink_files() {
    let dir = repo();
    let root = dir.path();
    std::fs::write(root.join(".gitignore"), ".env\nkeys/\n*.key\n").unwrap();
    std::fs::write(root.join(".env"), "TOKEN=secret\n").unwrap();
    std::fs::create_dir_all(root.join("keys")).unwrap();
    std::fs::write(root.join("keys/id_rsa"), "PRIVATE KEY\n").unwrap();
    std::fs::write(root.join("server.key"), "PRIVATE KEY\n").unwrap();
    std::fs::write(root.join("credentials.json"), "secret\n").unwrap();
    std::fs::write(root.join("notes.txt"), "safe\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("src/lib.rs"), root.join("link.txt")).unwrap();
    let mut r = rig(Scope::View, true);
    register(&mut r, root);

    let tree = ask_review(
        &mut r,
        PhoneOp::ReviewTree {
            project: "p1".into(),
            path: String::new(),
        },
    );
    let Payload::Tree { entries, .. } = payload(&tree) else {
        panic!("tree");
    };
    for hidden in [".env", "keys", "server.key", "credentials.json"] {
        assert!(
            !entries.iter().any(|entry| entry.name == hidden),
            "{hidden} was listed"
        );
    }
    assert!(entries.iter().any(|entry| entry.name == "notes.txt"));

    for path in [".env", "keys/id_rsa", "server.key", "credentials.json"] {
        let msgs = ask_review(
            &mut r,
            PhoneOp::ReviewPreview {
                project: "p1".into(),
                path: path.into(),
            },
        );
        let response = review_response(&msgs);
        assert!(!response.ok, "{path} preview was allowed");
        assert!(
            response
                .message
                .as_deref()
                .is_some_and(|m| m.contains("not available")),
            "{path}: {:?}",
            response.message
        );
    }
    let ignored_dir = ask_review(
        &mut r,
        PhoneOp::ReviewTree {
            project: "p1".into(),
            path: "keys".into(),
        },
    );
    assert!(!review_response(&ignored_dir).ok);
    let safe = ask_review(
        &mut r,
        PhoneOp::ReviewPreview {
            project: "p1".into(),
            path: "notes.txt".into(),
        },
    );
    assert!(review_response(&safe).ok);
    #[cfg(unix)]
    {
        let link = ask_review(
            &mut r,
            PhoneOp::ReviewPreview {
                project: "p1".into(),
                path: "link.txt".into(),
            },
        );
        let response = review_response(&link);
        assert!(!response.ok);
        assert!(
            response
                .message
                .as_deref()
                .is_some_and(|m| m.contains("Not a regular file")),
            "{:?}",
            response.message
        );
    }
    let changes = ask_review(
        &mut r,
        PhoneOp::ReviewChanges {
            project: "p1".into(),
            scope: ReviewScope::Unstaged,
        },
    );
    let Payload::Changes { changes: list, .. } = payload(&changes) else {
        panic!("changes");
    };
    for hidden in [".env", "keys/id_rsa", "server.key", "credentials.json"] {
        assert!(!list.iter().any(|change| change.path == hidden));
    }
    let diff = ask_review(
        &mut r,
        PhoneOp::ReviewDiff {
            project: "p1".into(),
            path: ".env".into(),
            scope: ReviewScope::Unstaged,
        },
    );
    assert!(!review_response(&diff).ok);
    let search = ask_review(
        &mut r,
        PhoneOp::ReviewSearch {
            project: "p1".into(),
            query: "credentials".into(),
        },
    );
    let Payload::Search { paths, .. } = payload(&search) else {
        panic!("search");
    };
    assert!(paths.is_empty());
}

#[cfg(unix)]
#[test]
fn blame_does_not_run_repo_textconv() {
    use std::os::unix::fs::PermissionsExt;
    let dir = repo();
    let root = dir.path();
    let marker = root.join("textconv-ran");
    let script = root.join("tc.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(root.join(".gitattributes"), "*.rs diff=evil\n").unwrap();
    git(root, &["add", ".gitattributes"]);
    git(root, &["commit", "-qm", "attributes"]);
    git(
        root,
        &["config", "diff.evil.textconv", script.to_str().unwrap()],
    );
    let mut r = rig(Scope::View, true);
    register(&mut r, root);
    let blame = ask_review(
        &mut r,
        PhoneOp::ReviewBlame {
            project: "p1".into(),
            path: "src/lib.rs".into(),
        },
    );
    assert!(review_response(&blame).ok);
    assert!(
        !marker.exists(),
        "git blame ran the repository textconv command"
    );
}
