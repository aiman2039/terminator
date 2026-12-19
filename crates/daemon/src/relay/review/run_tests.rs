use super::*;

#[test]
fn deadline_in_the_past_is_refused() {
    assert!(remaining(1).is_err());
    assert!(remaining(0).is_ok());
}

#[test]
fn ignored_fails_closed_when_git_cannot_answer() {
    let dir = tempfile::tempdir().unwrap();
    let past = Repo {
        root: dir.path().to_path_buf(),
        prefix: String::new(),
        project_root: dir.path().to_path_buf(),
        deadline_ms: crate::relay::now_ms().saturating_sub(1),
    };
    assert!(past.ignored("secret.txt").is_err());
    let missing = Repo {
        root: dir.path().join("missing"),
        prefix: String::new(),
        project_root: dir.path().to_path_buf(),
        deadline_ms: 0,
    };
    assert!(missing.ignored("secret.txt").is_err());
}

#[test]
fn read_limited_respects_deadline_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f");
    std::fs::write(&path, "hello").unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let past = crate::relay::now_ms().saturating_sub(1);
    assert!(read_limited(&mut file, 10, past).is_err());
    let previous = set_cancel(Some(Arc::new(AtomicBool::new(true))));
    assert!(read_limited(&mut file, 10, 0).is_err());
    set_cancel(previous);
}

#[test]
fn private_paths_cover_hidden_keys_and_credentials() {
    for path in [
        ".env",
        "sub/.ssh/id_rsa",
        "server.key",
        "cert.pem",
        "id_ed25519",
        "credentials.json",
        "secrets.yaml",
        "bundle.p12",
    ] {
        assert!(is_private_path(path), "{path}");
    }
    for path in ["src/lib.rs", ".github/workflows/ci.yml"] {
        if path.starts_with('.') {
            assert!(is_private_path(path));
        } else {
            assert!(!is_private_path(path), "{path}");
        }
    }
}

#[test]
fn git_meta_paths_are_refused_in_any_case() {
    for path in [".git", ".git/config", "sub/.GIT/HEAD", "a/.git"] {
        assert!(is_git_meta(path), "{path}");
        assert!(reject_git_meta(path).is_err());
    }
    for path in ["src/git.rs", ".github/workflows", "git/.gitignore"] {
        assert!(!is_git_meta(path), "{path}");
    }
}
