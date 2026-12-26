use super::*;

fn running(id: &str, blocked: &[&str]) -> BoardNow {
    BoardNow {
        id: id.into(),
        name: "Board".into(),
        running: true,
        total: blocked.len(),
        blocked: blocked
            .iter()
            .map(|key| ((*key).to_owned(), format!("{key}?")))
            .collect(),
        ..BoardNow::default()
    }
}

fn present(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn an_unread_board_keeps_its_previous_state_and_pushes_nothing() {
    let all = present(&["b1"]);
    let (seen, _) = diff(None, &[running("b1", &["a", "b"])], &all);
    let unread = BoardNow {
        id: "b1".into(),
        unread: true,
        ..BoardNow::default()
    };
    let (kept, pushes) = diff(Some(&seen), &[unread], &all);
    assert_eq!(kept, seen);
    assert_eq!(pushes.len(), 0);
    // Read again: nothing already seen is pushed a second time.
    let (_, pushes) = diff(Some(&kept), &[running("b1", &["a", "b", "c"])], &all);
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].keys, ["c"]);
}

#[test]
fn boards_beyond_the_newest_keep_their_state_until_deleted() {
    let (seen, _) = diff(None, &[running("old", &["a"])], &present(&["old"]));
    let (seen, _) = diff(Some(&seen), &[], &present(&["old"]));
    let (_, pushes) = diff(Some(&seen), &[running("old", &["a"])], &present(&["old"]));
    assert!(pushes.is_empty(), "no repeat when the board is read again");
    let (seen, _) = diff(Some(&seen), &[], &present(&[]));
    assert_eq!(seen.boards.len(), 0);
}

#[test]
fn pending_blocked_pushes_of_a_board_merge_their_tasks() {
    let all = present(&["b1"]);
    let (seen, _) = diff(None, &[running("b1", &[])], &all);
    let (_, first) = diff(Some(&seen), &[running("b1", &["a"])], &all);
    let (_, second) = diff(Some(&seen), &[running("b1", &["b"])], &all);
    let merged = first[0].merged(&second[0]);
    assert_eq!(merged.keys, ["a", "b"]);
    assert_eq!(merged.task, None);
    assert_eq!(merged.title, "Swarm · Board · 2 tasks need you");
    assert_eq!(first[0].merged(&first[0]), first[0]);
}

#[test]
fn questions_are_one_clean_line_within_the_byte_cap() {
    assert_eq!(
        clean_question("Deploy\u{202E}\n\ttoday?\u{200B} \u{7}now"),
        "Deploy today? now"
    );
    let long = clean_question(&"é".repeat(MAX_QUESTION_BYTES));
    assert!(long.len() <= MAX_QUESTION_BYTES);
    assert_eq!(long.chars().count(), MAX_QUESTION_BYTES / 2);
}
