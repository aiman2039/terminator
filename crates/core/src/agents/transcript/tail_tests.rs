use super::*;
use crate::agents::conversations::Roots;
use std::io::Write;
use std::path::{Path, PathBuf};

fn user(text: &str) -> String {
    format!(
        "{}\n",
        serde_json::json!({"type":"user","message":{"content": text}})
    )
}

fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

fn texts(tail: &Tail) -> Vec<String> {
    tail.transcript
        .turns()
        .map(|turn| match turn {
            Turn::User(text) => text.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

const NEVER: &dyn Fn() -> bool = &|| false;

#[test]
fn tail_reads_only_new_lines_and_keeps_a_partial_last_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &format!("{}{}", user("one"), user("two")));
    let mut tail = Tail::new(Agent::Claude);
    assert!(tail.poll(&path, NEVER).unwrap());
    assert_eq!(texts(&tail), ["one", "two"]);
    assert!(!tail.poll(&path, NEVER).unwrap(), "nothing new");
    let three = user("thrée ✓");
    let (head, rest) = three.split_at(12);
    append(&path, head);
    tail.poll(&path, NEVER).unwrap();
    assert_eq!(texts(&tail), ["one", "two"], "a partial line waits");
    append(&path, rest);
    tail.poll(&path, NEVER).unwrap();
    assert_eq!(texts(&tail), ["one", "two", "thrée ✓"]);
}

#[test]
fn a_shorter_file_starts_the_transcript_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    append(&path, &format!("{}{}", user("old one"), user("old two")));
    let mut tail = Tail::new(Agent::Claude);
    tail.poll(&path, NEVER).unwrap();
    std::fs::write(&path, user("new")).unwrap();
    assert!(tail.poll(&path, NEVER).unwrap());
    assert_eq!(texts(&tail), ["new"]);
}

#[test]
fn a_giant_line_is_skipped_whole_and_the_next_line_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let giant = user(&"g".repeat(LINE_BYTES + 10));
    append(
        &path,
        &format!("{}{giant}{}", user("before"), user("after")),
    );
    let mut tail = Tail::new(Agent::Claude);
    tail.poll(&path, NEVER).unwrap();
    assert_eq!(texts(&tail), ["before", "after"]);
    assert_eq!(tail.transcript.skipped, 1);
}

#[test]
fn the_first_read_takes_only_the_last_two_mebibytes_from_a_line_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let kept = user("first kept");
    let fill = usize::try_from(INITIAL_BYTES).unwrap() - kept.len();
    let filler = |size: usize| format!("{{\"type\":\"x\",\"p\":\"{}\"}}\n", "a".repeat(size - 20));
    let body = format!("{kept}{}{}", filler(fill / 2), filler(fill - fill / 2));
    assert_eq!(body.len() as u64, INITIAL_BYTES);
    append(&path, &format!("{}{body}", user("too old")));
    let mut tail = Tail::new(Agent::Claude);
    tail.poll(&path, NEVER).unwrap();
    assert_eq!(texts(&tail), ["first kept"]);
}

#[cfg(unix)]
#[test]
fn tail_refuses_symlinks_and_non_regular_files() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.jsonl");
    append(&real, &user("original"));
    let mut tail = Tail::new(Agent::Claude);
    assert!(tail.poll(&real, NEVER).unwrap());
    assert_eq!(texts(&tail), ["original"]);

    let link = dir.path().join("t.jsonl");
    let other = dir.path().join("other.jsonl");
    append(&other, &user("secret"));
    symlink(&other, &link).unwrap();
    assert!(tail.poll(&link, NEVER).is_err(), "symlink is refused");
    assert_eq!(texts(&tail), ["original"], "symlink target is never read");

    let mut fresh = Tail::new(Agent::Claude);
    assert!(fresh.poll(&link, NEVER).is_err());
    assert_eq!(texts(&fresh).len(), 0);

    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    assert!(tail.poll(&folder, NEVER).is_err(), "folder is refused");

    let fifo = dir.path().join("fifo.jsonl");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .is_ok_and(|status| status.success());
    if made {
        assert!(
            tail.poll(&fifo, NEVER).is_err(),
            "FIFO is refused without blocking"
        );
    }
}

#[test]
fn a_start_inside_a_line_drops_only_that_line() {
    let mut tail = Tail::new(Agent::Claude);
    tail.skipping = true;
    tail.feed(format!("e\"}}}}\n{}", user("whole")).as_bytes());
    assert_eq!(texts(&tail), ["whole"]);
}

fn roots(dir: &Path) -> Roots {
    Roots {
        claude_projects: Some(dir.join("projects")),
        codex_sessions: Some(dir.join("sessions")),
        connor_repos: Some(dir.join("repos")),
        cursor_chats: Some(dir.join("chats")),
        grok_sessions: Some(dir.join("grok")),
    }
}

fn touch(path: &Path) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
    path.to_path_buf()
}

#[test]
fn locate_finds_only_the_exact_verified_id() {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path());
    let project = PathBuf::from("/w/app");
    let claude = touch(&dir.path().join("projects/-w-app/abc-1.jsonl"));
    touch(&dir.path().join("projects/-w-app/newer-2.jsonl"));
    let sub = touch(&dir.path().join("projects/-w-app-sub/sub-3.jsonl"));
    let codex = touch(
        &dir.path()
            .join("sessions/2026/12/15/rollout-2026-12-15T13-08-30-c0de-1.jsonl"),
    );
    touch(
        &dir.path()
            .join("sessions/2026/12/16/rollout-2026-12-16T00-00-00-other.jsonl"),
    );
    let connor = touch(&dir.path().join("repos/app-ab12/threads/t-1.jsonl"));
    let cursor = touch(&dir.path().join("chats/ws/t-2/store.db"));
    let grok = touch(&dir.path().join("grok/%2Fw/t-3/chat_history.jsonl"));
    let found = |agent, id: &str| locate(&roots, agent, id, std::slice::from_ref(&project));
    assert_eq!(found(Agent::Connor, "t-1"), Some(connor));
    assert_eq!(found(Agent::Connor, "missing"), None);
    assert_eq!(found(Agent::Cursor, "t-2"), Some(cursor));
    assert_eq!(found(Agent::Cursor, "missing"), None);
    assert_eq!(found(Agent::Grok, "t-3"), Some(grok));
    assert_eq!(found(Agent::Grok, "missing"), None);
    assert_eq!(found(Agent::Claude, "abc-1"), Some(claude));
    assert_eq!(
        found(Agent::Claude, "sub-3"),
        Some(sub),
        "a subfolder start"
    );
    assert_eq!(
        found(Agent::Claude, "missing"),
        None,
        "never the newest file"
    );
    assert_eq!(found(Agent::Codex, "c0de-1"), Some(codex));
    assert_eq!(found(Agent::Codex, "missing"), None);
    assert_eq!(found(Agent::Claude, "../abc-1"), None, "not a plain id");
    assert_eq!(found(Agent::Codex, "c0de 1"), None);
}
