//! Review preview of a file as it was at one commit (`review_preview.rev`).
use super::review::{ask_review, git, payload, preview_op, register, repo, review_response};
use super::terminal::{Rig, rig};
use terminator_core::remote_relay::Scope;
use terminator_relay_proto::review::Payload;

fn preview_at(r: &mut Rig, path: &str, rev: &str) -> Vec<super::terminal::Msg> {
    ask_review(r, preview_op(path.into(), rev))
}

#[test]
fn preview_reads_a_file_at_a_full_commit_hash() {
    let dir = repo();
    let root = dir.path();
    let base = git(root, &["rev-parse", "main"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    std::fs::write(root.join("gone.txt"), "old text\n").unwrap();
    std::fs::write(root.join("blob.bin"), b"a\0b").unwrap();
    std::fs::write(root.join("dot.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    git(root, &["add", "gone.txt", "blob.bin", "dot.png"]);
    git(root, &["commit", "-qm", "add files"]);
    let added = git(root, &["rev-parse", "HEAD"]);
    git(root, &["rm", "-q", "gone.txt"]);
    git(root, &["commit", "-qm", "remove gone"]);
    let mut r = rig(Scope::View, true);
    register(&mut r, root);

    for (rev, want) in [(&base, "one\ntwo\nthree\n"), (&head, "one\nTWO\nthree\n")] {
        let msgs = preview_at(&mut r, "src/lib.rs", rev);
        let Payload::Preview { preview } = payload(&msgs) else {
            panic!("preview");
        };
        assert_eq!(preview.text, want);
        assert_eq!(preview.rev.as_deref(), Some(rev.as_str()));
        assert!(!preview.binary && !preview.truncated);
        assert_eq!(preview.bytes, want.len() as u64);
    }
    // A file deleted since that commit still opens at that commit.
    let msgs = preview_at(&mut r, "gone.txt", &added);
    let Payload::Preview { preview } = payload(&msgs) else {
        panic!("gone");
    };
    assert_eq!(preview.text, "old text\n");
    let msgs = preview_at(&mut r, "blob.bin", &added);
    let Payload::Preview { preview } = payload(&msgs) else {
        panic!("binary");
    };
    assert!(preview.binary && preview.text.is_empty() && preview.base64.is_none());
    let msgs = preview_at(&mut r, "dot.png", &added);
    let Payload::Preview { preview } = payload(&msgs) else {
        panic!("image");
    };
    assert_eq!(preview.media_type.as_deref(), Some("image/png"));
    assert!(preview.base64.is_some());
    // Without rev the working tree file is read and no rev is echoed.
    let msgs = preview_at(&mut r, "src/lib.rs", "");
    let Payload::Preview { preview } = payload(&msgs) else {
        panic!("current");
    };
    assert!(preview.text.contains("four") && preview.rev.is_none());
}

#[test]
fn preview_at_a_commit_refuses_bad_revs_paths_and_private_files() {
    let dir = repo();
    let root = dir.path();
    std::fs::write(root.join("server.key"), "PRIVATE KEY\n").unwrap();
    std::fs::write(root.join("later.txt"), "x\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("src/lib.rs", root.join("link.txt")).unwrap();
    git(root, &["add", "-f", "."]);
    git(root, &["commit", "-qm", "more"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    std::fs::write(root.join(".gitignore"), "later.txt\n").unwrap();
    let mut r = rig(Scope::View, true);
    register(&mut r, root);

    // Short hashes, names and bad paths are refused at decode (relay-proto).
    let missing = "0".repeat(head.len());
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    for (path, rev) in [
        ("src/lib.rs", missing.as_str()),
        ("src/lib.rs", tree.as_str()),
        ("src", head.as_str()),
        ("nope.txt", head.as_str()),
        ("server.key", head.as_str()),
        ("later.txt", head.as_str()),
        (".git/config", head.as_str()),
        #[cfg(unix)]
        ("link.txt", head.as_str()),
    ] {
        let msgs = preview_at(&mut r, path, rev);
        assert!(!review_response(&msgs).ok, "{path} @ {rev}");
    }
}
