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
        filters: Vec::new(),
    };
    assert!(past.ignored("secret.txt").is_err());
    let missing = Repo {
        root: dir.path().join("missing"),
        prefix: String::new(),
        project_root: dir.path().to_path_buf(),
        deadline_ms: 0,
        filters: Vec::new(),
    };
    assert!(missing.ignored("secret.txt").is_err());
}

#[cfg(unix)]
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Every command that a hostile `.git/config` names here writes a marker.
#[cfg(unix)]
#[test]
fn a_hostile_git_config_runs_no_command() {
    use terminator_relay_proto::review::Scope;
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let script = |name: &str, body: String| {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    };
    let evil = script("evil", format!("echo x >> '{}'\ncat", marker.display()));
    let signer = script(
        "signer",
        "cat >/dev/null\necho '[GNUPG:] SIG_CREATED ' >&2\n\
         echo '-----BEGIN PGP SIGNATURE-----'\necho x\necho '-----END PGP SIGNATURE-----'"
            .into(),
    );
    let signer = format!("gpg.program={signer}");
    let sub = dir.path().join("sub");
    let main = dir.path().join("main");
    for repo in [&sub, &main] {
        std::fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        std::fs::write(repo.join("b.txt"), "one\n").unwrap();
        std::fs::write(
            repo.join(".gitattributes"),
            "a.txt filter=evil\nb.txt filter=e=vil\n",
        )
        .unwrap();
        git(repo, &["add", "."]);
        git(repo, &["-c", &signer, "commit", "-q", "-S", "-m", "one"]);
    }
    let from = sub.to_string_lossy().into_owned();
    git(&main, &["submodule", "add", "-q", &from, "mod"]);
    git(&main, &["commit", "-q", "-m", "module"]);
    for repo in [&main, &main.join("mod")] {
        for name in ["evil", "e=vil"] {
            git(repo, &["config", &format!("filter.{name}.clean"), &evil]);
            git(
                repo,
                &["config", &format!("filter.{name}.required"), "true"],
            );
        }
        git(repo, &["config", "core.fsmonitor", &evil]);
        git(repo, &["config", "log.showSignature", "true"]);
        git(repo, &["config", "gpg.program", &evil]);
        std::fs::write(repo.join("a.txt"), "two\n").unwrap();
        std::fs::write(repo.join("b.txt"), "two\n").unwrap();
    }
    // Control: plain Git does run the configured commands.
    for plain in [["status", "--porcelain"], ["log", "--oneline"]] {
        let _ = std::fs::remove_file(&marker);
        git(&main, &plain);
        assert!(marker.exists(), "{plain:?} is hostile");
    }
    std::fs::remove_file(&marker).unwrap();

    let repo = Repo::open(&main, 0).unwrap();
    let changes = super::super::status::changes(&repo, Scope::Unstaged).unwrap();
    let text = serde_json::to_string(&changes).unwrap();
    assert!(text.contains("a.txt") && text.contains("b.txt"), "{text}");
    let diff = super::super::status::diff(&repo, Scope::Unstaged, "b.txt").unwrap();
    assert!(serde_json::to_string(&diff).unwrap().contains("+two"));
    super::super::history::history(&repo, "a.txt").unwrap();
    super::super::history::blame(&repo, "a.txt").unwrap();
    assert!(!marker.exists(), "review ran a configured command");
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
