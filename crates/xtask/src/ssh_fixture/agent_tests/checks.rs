use super::*;

pub(super) fn verify_refusals(h: &Harness, target: &agent::Target) -> Result<()> {
    let paths = Paths::at(h.root.clone());
    let submit = |binding: agent::Target, prompt: String| {
        agent::request(
            &paths,
            &target.session,
            Action::Run {
                target: binding,
                turn: terminator_core::id(),
                prompt,
            },
        )
    };
    let mut wrong = target.clone();
    wrong.host = "wrong.invalid".into();
    let mut stale = target.clone();
    stale.challenge = terminator_core::id();
    let mut other_model = target.clone();
    other_model.model = None;
    for (response, reason) in [
        (submit(wrong, "test".into()), "Wrong remote agent"),
        (
            submit(target.clone(), "x".repeat(128 * 1024 + 1)),
            "Expected a prompt up to 128 KiB",
        ),
        (submit(stale, "test".into()), "Agent assignment changed."),
        (
            submit(other_model, "test".into()),
            "Agent assignment changed.",
        ),
    ] {
        let error = response.unwrap_err();
        assert!(matches!(error, agent::CallError::Refused(_)), "{error}");
        assert_eq!(error.to_string(), reason);
    }
    Ok(())
}

pub(super) fn verify_slow_git(h: &Harness, target: &agent::Target) -> Result<()> {
    let paths = Paths::at(h.root.clone());
    let sid = target.session.clone();
    let slow = h.root.join("slow-git");
    let checking = h.root.join("git-checking");
    fs::write(&slow, "")?;
    let preflight = std::thread::spawn(move || agent::request(&paths, &sid, Action::Preflight));
    h.wait(|_| checking.exists(), 10)?;
    let check = agent::request(&Paths::at(h.root.clone()), &target.session, Action::Check)?;
    assert_eq!(check.phase, Phase::Done);
    assert!(checking.exists(), "the Mosh check waited for Git");
    fs::remove_file(slow)?;
    preflight.join().unwrap()?;
    Ok(())
}

pub(super) fn verify_after_commit(h: &Harness, target: &agent::Target) -> Result<()> {
    let paths = Paths::at(h.root.clone());
    let call = |action| agent::request(&paths, &target.session, action);
    let ready = call(Action::Preflight)?;
    assert_eq!(ready.head, target.head);
    assert_ne!(ready.current_head, target.head);
    assert!(!ready.current_head.is_empty());
    let turn = terminator_core::id();
    call(Action::Run {
        target: target.clone(),
        turn: turn.clone(),
        prompt: "follow after commit".into(),
    })?;
    h.wait(
        |_| call(Action::Poll { turn: turn.clone() }).is_ok_and(|r| r.phase == Phase::Done),
        12,
    )?;
    let next = call(Action::Preflight)?;
    assert_eq!(next.thread, target.thread);
    assert_eq!(next.current_head, ready.current_head);
    assert_eq!(next.turn, turn);
    Ok(())
}

pub(super) fn verify_isolation(h: &Harness, root: &Path, target: &mut agent::Target) -> Result<()> {
    let paths = Paths::at(h.root.clone());
    let call = |action| agent::call(&paths, &target.session, action);
    let folder = Path::new(&target.folder);
    let moved = folder.with_extension("original");
    fs::rename(folder, &moved)?;
    std::os::unix::fs::symlink(root, folder)?;
    assert!(call(Action::Preflight).is_err());
    let turn = terminator_core::id();
    call(Action::Run {
        target: target.clone(),
        turn: turn.clone(),
        prompt: "wrong checkout".into(),
    })
    .map_err(anyhow::Error::msg)?;
    h.wait(
        |_| call(Action::Poll { turn: turn.clone() }).is_ok_and(|r| r.phase == Phase::Failed),
        10,
    )?;
    assert!(!root.join("received").exists());
    fs::remove_file(folder)?;
    fs::rename(moved, folder)?;
    target.challenge = terminator_core::id();
    call(Action::Verify {
        challenge: target.challenge.clone(),
    })
    .map_err(anyhow::Error::msg)?;
    h.wait(
        |_| call(Action::Check).is_ok_and(|r| r.phase == Phase::Ready),
        10,
    )?;
    git(folder, &["checkout", "-b", "different"])?;
    assert!(call(Action::Preflight).is_err());
    git(
        folder,
        &["checkout", &format!("terminator/{}", target.session)],
    )?;
    call(Action::Preflight).map_err(anyhow::Error::msg)?;
    Ok(())
}

pub(super) fn verify_paste(h: &Harness, target: &agent::Target) -> Result<()> {
    let paths = Paths::at(h.root.clone());
    let check = || agent::call(&paths, &target.session, Action::Check).map_err(anyhow::Error::msg);
    let received = Path::new(&target.folder).join("received");
    let before = check()?.turn;
    let mut stream = h.attach(&serde_json::json!({"id": target.session}))?;
    h.write(&mut stream, "\x1b[200~line one\rline two\x1b[201~")?;
    h.wait(
        |_| {
            h.history(&target.session)
                .is_ok_and(|s| s.contains("line two"))
        },
        10,
    )?;
    assert_eq!(check()?.turn, before);
    assert!(!fs::read_to_string(&received)?.contains("line one"));
    h.write(&mut stream, "\r")?;
    h.wait(
        |_| check().is_ok_and(|r| r.phase == Phase::Done && r.turn != before),
        10,
    )?;
    assert!(fs::read_to_string(&received)?.ends_with("line one\nline two\n"));
    h.write(&mut stream, "oversized\r")?;
    h.wait(|_| check().is_ok_and(|r| r.phase == Phase::Failed), 10)?;
    assert!(check()?.error.contains("1 MiB"));
    Ok(())
}

pub(super) fn verify_start_and_exit(
    h: &Harness,
    bin: &Path,
    project: &str,
    target: &agent::Target,
) -> Result<()> {
    let single = "version = 1\nname = \"Single\"\n[[step]]\nid = \"one\"\ncommand = \"codex --model gpt-test\"\nprompt = \"hold\"\n";
    fs::write(
        flow::files::path_of(&h.root.join("checkout"), "demo")?,
        single,
    )?;
    let assignments = Assignments {
        digest: flow::machines::digest(&flow::parse(single)?).map_err(anyhow::Error::msg)?,
        targets: [("one".into(), target.clone())].into(),
    };
    fs::write(h.root.join("delay"), "")?;
    let mut runner = launch(h, bin, (project, "cancelled"), &assignments)?;
    let dir = h.root.join(flow::RUN_DIR).join("cancelled");
    h.wait(|_| h.root.join("checking").exists(), 10)?;
    assert_eq!(
        flow::control::read_state(&dir)?.status("one"),
        flow::StepStatus::Waiting
    );
    flow::control::cancel(&dir)?;
    assert!(!wait_child(&mut runner.0, Duration::from_secs(2))?.success());
    assert_eq!(
        flow::control::read_state(&dir)?.status("one"),
        flow::StepStatus::Cancelled
    );
    fs::remove_file(h.root.join("delay"))?;

    let mut runner = launch(h, bin, (project, "exit"), &assignments)?;
    let dir = h.root.join(flow::RUN_DIR).join("exit");
    let received = Path::new(&target.folder).join("received");
    h.wait(
        |_| fs::read_to_string(&received).is_ok_and(|s| s.contains("hold")),
        15,
    )?;
    let mut stream = h.attach(&serde_json::json!({"id": target.session}))?;
    h.write(&mut stream, "\x04")?;
    assert!(!wait_child(&mut runner.0, Duration::from_secs(20))?.success());
    let state = flow::control::read_state(&dir)?;
    assert_eq!(state.status("one"), flow::StepStatus::Failed);
    assert!(state.ended && state.steps.get("one").context("missing step")?.exited);
    assert_eq!(fs::read_to_string(received)?.matches("hold").count(), 1);
    Ok(())
}
