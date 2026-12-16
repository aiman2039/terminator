use super::*;
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository with one commit at `parent/project`, or `None` without Git.
fn repository(parent: &Path) -> Option<std::path::PathBuf> {
    crate::find_executable("git")?;
    let root = parent.join("project");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "a").unwrap();
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-q", "-m", "first"]);
    Some(root)
}

/// Runs a script the way the daemon does on the host: `sh -c SCRIPT`.
fn run(script: &str) -> std::process::Output {
    Command::new("sh").arg("-c").arg(script).output().unwrap()
}

#[test]
fn branch_and_start_that_look_like_options_are_refused_before_ssh() {
    let ok = validate("/w/app", "/w/app-task", "terminator/task", "HEAD");
    assert_eq!(ok, Ok(()));
    for branch in ["-b", "--force", "", "a b", "a\nb", "@{-1}", "x@{u}"] {
        assert!(
            matches!(
                validate("/w/app", "/w/t", branch, "HEAD"),
                Err(WorktreeError::InvalidBranch { .. })
            ),
            "{branch:?}"
        );
    }
    for start in ["-HEAD", "--upload-pack=x", "", "a b"] {
        assert!(
            matches!(
                validate("/w/app", "/w/t", "b", start),
                Err(WorktreeError::InvalidStart { .. })
            ),
            "{start:?}"
        );
    }
}

#[test]
fn the_worktree_folder_must_be_a_new_sibling_of_the_project_folder() {
    for sibling in [
        "relative",
        "/w/app",
        "/w/app/",
        "/w/app/inside",
        "/elsewhere/t",
        "/w/../t",
        "/w/./t",
        "/w/t\n",
    ] {
        assert!(
            validate("/w/app", sibling, "b", "HEAD").is_err(),
            "{sibling:?}"
        );
    }
    assert!(validate("/w/app/", "/w/t", "b", "HEAD").is_ok());
    assert_eq!(
        default_sibling("/w/app", "terminator/fix"),
        "/w/terminator-fix"
    );
    assert_eq!(default_sibling("/app", "b"), "/b");
    assert_eq!(leaf("/w/terminator-fix"), "terminator-fix");
}

#[test]
fn tmux_command_names_the_session_without_shell_characters() {
    assert_eq!(tmux_command("fix login"), "tmux new -A -s fix-login");
    assert_eq!(tmux_command("$(rm -rf ~)"), "tmux new -A -s rm--rf");
    assert_eq!(tmux_command(""), "tmux new -A -s task");
}

#[test]
fn every_typed_value_is_quoted_and_follows_an_end_of_options_marker() {
    let script = add_script("/w/my app", "/w/x'y", "b;id", "HEAD");
    assert!(script.contains("cd -- '/w/my app'"));
    assert!(script.contains("check-ref-format --branch 'b;id'"));
    assert!(script.contains("--end-of-options 'HEAD^{commit}'"));
    assert!(script.contains("-b 'b;id' -- '/w/x'\\''y' \"$commit\""));
}

#[test]
fn add_script_creates_the_worktree_and_prints_its_start_commit() {
    let dir = tempfile::tempdir().unwrap();
    let Some(root) = repository(dir.path()) else {
        return;
    };
    let head = git(&root, &["rev-parse", "HEAD"]);
    let sibling = dir.path().join("task 1");
    let (root_text, sibling_text) = (root.to_str().unwrap(), sibling.to_str().unwrap());
    // `;` and `$` are legal in a ref name; quoting keeps them a name.
    let branch = "t/a;touch$IFS/tmp/terminator-pwned";
    let out = run(&add_script(root_text, sibling_text, branch, "main"));
    assert!(out.status.success(), "{out:?}");
    assert_eq!(parse_commit(&out.stdout).as_deref(), Some(head.as_str()));
    assert!(sibling.join("a.txt").exists());
    assert_eq!(git(&sibling, &["branch", "--show-current"]), branch);
    // A second add to the same folder is refused before Git runs.
    let again = run(&add_script(root_text, sibling_text, "other", "main"));
    assert_eq!(again.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));
}

#[test]
fn add_script_refuses_a_bad_branch_or_start_without_creating_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let Some(root) = repository(dir.path()) else {
        return;
    };
    let sibling = dir.path().join("t");
    let (root_text, sibling_text) = (root.to_str().unwrap(), sibling.to_str().unwrap());
    let bad_branch = run(&add_script(root_text, sibling_text, "a..b", "main"));
    assert!(String::from_utf8_lossy(&bad_branch.stderr).contains("Invalid branch name"));
    let bad_start = run(&add_script(root_text, sibling_text, "b", "nope"));
    assert!(String::from_utf8_lossy(&bad_start.stderr).contains("Invalid starting revision"));
    assert!(!sibling.exists());
}

#[test]
fn summary_reads_branch_last_commit_and_dirty_state() {
    let dir = tempfile::tempdir().unwrap();
    let Some(root) = repository(dir.path()) else {
        return;
    };
    let root_text = root.to_str().unwrap();
    let out = run(&summary_script(root_text));
    let summary = parse_summary(&out.stdout).unwrap();
    assert_eq!(summary.branch.as_deref(), Some("main"));
    assert_eq!(summary.subject, "first");
    assert_eq!(summary.head.len(), 40);
    assert!(summary.time > 0 && !summary.dirty);
    std::fs::write(root.join("new.txt"), "n").unwrap();
    let out = run(&summary_script(root_text));
    assert!(parse_summary(&out.stdout).unwrap().dirty);
    let outside = run(&summary_script(dir.path().to_str().unwrap()));
    assert!(!outside.status.success());
}

#[test]
fn only_a_full_commit_hash_is_accepted_as_the_start() {
    let hash = "a".repeat(40);
    assert_eq!(
        parse_commit(format!("noise\n{hash}\n").as_bytes()),
        Some(hash)
    );
    assert_eq!(parse_commit(b"abc\n"), None);
    assert_eq!(parse_commit(b""), None);
}
