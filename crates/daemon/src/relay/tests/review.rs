//! Read-only project review (`remote-review-v1`): permissions, bounds and
//! every local operation through the real relay request path.
use super::terminal::{Msg, response, rig};
use crate::server::relock;
use std::path::Path;
use std::process::Command;
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::app::{PhoneOp, Response};
use terminator_relay_proto::review::{Payload, Scope as ReviewScope};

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

#[test]
fn review_needs_terminal_access_and_view_scope() {
    let mut r = rig(Scope::Control, false);
    let op = PhoneOp::ReviewSummary {
        project: "p1".into(),
    };
    assert_eq!(
        review_response(&r.ask(op.clone())).error.as_deref(),
        Some("forbidden")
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
        review_response(&notices.ask(op.clone())).error.as_deref(),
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
        review_response(&notices.ask(op)).error.as_deref(),
        Some("forbidden")
    );
}

#[test]
fn view_scope_reviews_a_local_project_read_only() {
    let dir = repo();
    let mut r = rig(Scope::View, true);
    register(&mut r, dir.path());
    let summary = r.ask(PhoneOp::ReviewSummary {
        project: "p1".into(),
    });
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

    let unstaged = r.ask(PhoneOp::ReviewChanges {
        project: "p1".into(),
        scope: ReviewScope::Unstaged,
    });
    let Payload::Changes { changes, .. } = payload(&unstaged) else {
        panic!("changes");
    };
    assert!(
        changes
            .iter()
            .any(|c| c.path == "new.txt" && c.status == "??")
    );
    assert!(changes.iter().any(|c| c.path == "src/lib.rs"));

    let staged = r.ask(PhoneOp::ReviewChanges {
        project: "p1".into(),
        scope: ReviewScope::Staged,
    });
    let Payload::Changes { changes, .. } = payload(&staged) else {
        panic!("staged");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "staged.txt");

    let branch = r.ask(PhoneOp::ReviewChanges {
        project: "p1".into(),
        scope: ReviewScope::Branch,
    });
    let Payload::Changes { changes, .. } = payload(&branch) else {
        panic!("branch");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "src/lib.rs");

    let diff = r.ask(PhoneOp::ReviewDiff {
        project: "p1".into(),
        path: "src/lib.rs".into(),
        scope: ReviewScope::Unstaged,
    });
    let Payload::Diff { unified, added, .. } = payload(&diff) else {
        panic!("diff");
    };
    assert!(unified.contains("+four"), "{unified}");
    assert!(*added >= 1);

    let new_diff = r.ask(PhoneOp::ReviewDiff {
        project: "p1".into(),
        path: "new.txt".into(),
        scope: ReviewScope::Unstaged,
    });
    let Payload::Diff { unified, .. } = payload(&new_diff) else {
        panic!("untracked diff");
    };
    assert!(
        unified.contains("+hello") && unified.contains("+world"),
        "{unified}"
    );

    let branch_diff = r.ask(PhoneOp::ReviewDiff {
        project: "p1".into(),
        path: "src/lib.rs".into(),
        scope: ReviewScope::Branch,
    });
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
    let summary = r.ask(PhoneOp::ReviewSummary {
        project: "p1".into(),
    });
    assert!(response(&summary).ok);

    let tree = r.ask(PhoneOp::ReviewTree {
        project: "p1".into(),
        path: String::new(),
    });
    let Payload::Tree { entries, .. } = payload(&tree) else {
        panic!("tree");
    };
    assert!(entries.iter().any(|e| e.name == "src" && e.directory));
    assert!(entries.iter().any(|e| e.name == "new.txt" && !e.directory));
    assert!(!entries.iter().any(|e| e.name == ".git"));

    let search = r.ask(PhoneOp::ReviewSearch {
        project: "p1".into(),
        query: "lib".into(),
    });
    let Payload::Search { paths, .. } = payload(&search) else {
        panic!("search");
    };
    assert_eq!(paths, &vec!["src/lib.rs".to_owned()]);

    let preview = r.ask(PhoneOp::ReviewPreview {
        project: "p1".into(),
        path: "src/lib.rs".into(),
    });
    let Payload::Preview { preview } = payload(&preview) else {
        panic!("preview");
    };
    assert!(preview.text.contains("four"));
    assert!(!preview.binary && !preview.truncated);

    let absolute = dir.path().join("src/lib.rs");
    let absolute = r.ask(PhoneOp::ReviewPreview {
        project: "p1".into(),
        path: absolute.to_string_lossy().into_owned(),
    });
    let Payload::Preview { preview } = payload(&absolute) else {
        panic!("absolute preview");
    };
    assert_eq!(preview.path, "src/lib.rs");
    assert!(preview.text.contains("four"));

    let big = "x".repeat(30 * 1024);
    std::fs::write(dir.path().join("big.txt"), &big).unwrap();
    let truncated = r.ask(PhoneOp::ReviewPreview {
        project: "p1".into(),
        path: "big.txt".into(),
    });
    let Payload::Preview { preview } = payload(&truncated) else {
        panic!("truncated preview");
    };
    assert!(preview.truncated && preview.text.len() <= 24 * 1024);

    let history = r.ask(PhoneOp::ReviewHistory {
        project: "p1".into(),
        path: "src/lib.rs".into(),
    });
    let Payload::History { commits, .. } = payload(&history) else {
        panic!("history");
    };
    assert!(commits.iter().any(|c| c.subject == "change lib (#12)"));

    let blame = r.ask(PhoneOp::ReviewBlame {
        project: "p1".into(),
        path: "src/lib.rs".into(),
    });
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
    let commit = r.ask(PhoneOp::ReviewCommit {
        project: "p1".into(),
        hash,
    });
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
    let missing = r.ask(PhoneOp::ReviewSummary {
        project: "nope".into(),
    });
    assert_eq!(
        review_response(&missing).error.as_deref(),
        Some("not_found")
    );
    let bad = r.ask(PhoneOp::ReviewPreview {
        project: "p1".into(),
        path: "missing.txt".into(),
    });
    assert_eq!(review_response(&bad).error.as_deref(), Some("failed"));
    let outside_abs = r.ask(PhoneOp::ReviewPreview {
        project: "p1".into(),
        path: "/etc/hosts".into(),
    });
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
    let unsupported = r.ask(PhoneOp::ReviewSummary {
        project: "r1".into(),
    });
    assert_eq!(
        review_response(&unsupported).error.as_deref(),
        Some("unsupported")
    );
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
