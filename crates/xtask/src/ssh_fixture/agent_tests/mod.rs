//! Run after building terminator-daemon and terminator-hook. Only
//! loopback Mosh and disposable local Git worktrees, no SSH server or API.
mod checks;
mod ssh;
mod swarm;

use super::{add, remote_project, rpc};
use crate::harness::{Harness, Process, git, id, wait_child};
use anyhow::{Context, Result, bail, ensure};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Stdio, time::Duration};
use terminator_core::{
    Paths, Request, Response, Session,
    flow::{self, machines::Assignments},
    remote::agent::{self, Action, CreateRequest, Phase, Provider, Report, Transport},
    ssh::SshOptions,
};

/// The fake Codex refuses to run without this model, so every call of the
/// conversation must carry it.
const MODEL: &str = "gpt-test";

const FIXTURE: &str = r#"#!/usr/bin/env python3
import json, os, sys, subprocess, time
name = os.path.basename(sys.argv[0])
if name == "git":
    if "--show-toplevel" in sys.argv and os.path.exists(os.path.expanduser("~/slow-git")):
        marker = os.path.expanduser("~/git-checking")
        open(marker, "w").close()
        time.sleep(3)
        os.remove(marker)
    os.environ["PATH"] = os.environ["PATH"].split(":", 1)[1]
    os.execvp("git", sys.argv)
if name == "ssh":
    if "-G" in sys.argv:
        print("hostname 127.0.0.1\nport 22")
        sys.exit()
    if "-O" in sys.argv:
        sys.exit(1)
    os.environ["SSH_CONNECTION"] = "127.0.0.1 12345 127.0.0.1 22"
    cmd = sys.argv[-1]
    if "mosh-server new" in cmd:
        os.execl("/bin/sh", "sh", "-c", cmd.replace("mosh-server new -s", "mosh-server new -i 127.0.0.1"))
    assert cmd.startswith("exec python3")
    data = sys.stdin.buffer.read()
    op = json.loads(data)[1]["op"]
    if op == "Preflight" and os.path.exists(os.path.expanduser("~/delay")):
        open(os.path.expanduser("~/checking"), "w").close()
        time.sleep(3)
    result = subprocess.run(["sh","-c",cmd],input=data,stdout=subprocess.PIPE)
    # Drop the submission reply after the worker took it. Poll must
    # recover the result by turn ID without a second submission.
    if op == "Run" and json.loads(data)[1]["prompt"] in ("first", "second", "hold"):
        sys.exit(1)
    sys.stdout.buffer.write(result.stdout)
    sys.exit(result.returncode)
if sys.argv[1] in ("login", "auth"):
    print('{"loggedIn":true}')
    sys.exit()
if os.environ.get("TERMINATOR_FLOW_JOB"):
    assert "codex result" in sys.argv[-1] and "claude result" in sys.argv[-1]
    assert "x" * 4080 + "tail" in sys.argv[-1] and "tailextra" not in sys.argv[-1]
    print(json.dumps(dict(session_id="review",result="Both received",is_error=False)))
    sys.exit()
at = sys.argv.index("--model") if "--model" in sys.argv else None
assert (at and sys.argv[at + 1]) == ("gpt-test" if name == "codex" else None), sys.argv
prompt = sys.stdin.read()
thread = name + "-session"
if "PONG" in prompt:
    text = "PONG " + ("wrong" if "00000000-0000-0000-0000-000000000000" in prompt else prompt.split()[-1])
else:
    if thread not in sys.argv:
        sys.exit(3)
    with open("received", "a") as log:
        log.write(prompt + "\n")
    if prompt == "first":
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.com",
                        "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
                        "commit", "--quiet", "--allow-empty", "-m", "agent commit"], check=True)
    if prompt == "oversized":
        print("z" * 1048577)
        sys.exit()
    if "hold" in prompt.splitlines():
        time.sleep(6)
    text = name + " result"
    if name == "codex":
        for _ in range(20):
            print(json.dumps(dict(type="item.started",detail="z" * 100000)))
        text += "x" * 4080 + "tail" + "extra"
if name == "claude":
    print(json.dumps(dict(session_id=thread,result=text,is_error=False)))
else:
    print(json.dumps(dict(type="thread.started",thread_id=thread)))
    print(json.dumps(dict(type="item.completed",item=dict(type="agent_message",text=text))))
    print(json.dumps(dict(type="turn.completed")))
"#;

const FLOW: &str = r#"version = 1
name = "Two hosts"
[[step]]
id = "one"
command = "codex --model gpt-test"
prompt = "first"
[[step]]
id = "two"
command = "claude"
prompt = "second"
[[step]]
id = "local"
needs = ["one","two"]
command = "claude"
prompt = "Read both answers."
"#;

fn wait_for(h: &Harness, session: &Session, wanted: Phase) -> Result<Report> {
    let paths = Paths::at(h.root.clone());
    let mut last = Err(String::new());
    let waited = h.wait(
        |_| {
            last = agent::call(&paths, &session.id, Action::Check);
            last.as_ref()
                .is_ok_and(|r| r.phase == wanted || r.phase == Phase::Failed)
        },
        15,
    );
    ensure!(
        waited.is_ok(),
        "No {wanted:?}. Last check {last:?}. Terminal {:?}",
        h.history(&session.id)
    );
    let report = last.map_err(anyhow::Error::msg)?;
    ensure!(report.phase == wanted, "{report:?}");
    Ok(report)
}

fn connect(h: &Harness, root: &Path, host: &str, provider: Provider) -> Result<agent::Target> {
    let mut project = remote_project(
        host,
        SshOptions {
            host: host.into(),
            ..Default::default()
        },
    );
    project.root = root.display().to_string();
    project.shell_command = Some("exit 12".into());
    project.mosh_command = Some("exit 13".into());
    let project = add(h, &project)?;
    start(h, project, (Transport::Mosh, provider))
}

/// Connects, starts and verifies one agent. Codex starts with [`MODEL`].
fn start(h: &Harness, project: String, kind: (Transport, Provider)) -> Result<agent::Target> {
    start_agent(h, project, kind, false)
}

/// `another`: one more agent on a host that has one.
fn start_agent(
    h: &Harness,
    project: String,
    (transport, provider): (Transport, Provider),
    another: bool,
) -> Result<agent::Target> {
    let create = |project, another| {
        Request::CreateRemoteAgent(CreateRequest {
            project,
            transport,
            another,
        })
    };
    let Response::Created(session) = rpc(h, create(project, another))? else {
        bail!("No session")
    };
    let paths = Paths::at(h.root.clone());
    let connected = wait_for(h, &session, Phase::Connected)?;
    assert!(agent::call(&paths, &session.id, Action::Preflight).is_err());
    let Response::Created(again) = rpc(h, create(session.project_id.clone(), false))? else {
        bail!("No existing session")
    };
    assert_eq!(session.id == again.id, !another);
    assert!(connected.target(&session).is_none());
    let call = |action| agent::call(&paths, &session.id, action).map_err(anyhow::Error::msg);
    let model = (provider == Provider::Codex).then(|| MODEL.to_owned());
    call(Action::Setup {
        provider,
        model: model.clone(),
    })?;
    let started = wait_for(h, &session, Phase::Started)?;
    assert!(started.target(&session).is_none());
    assert!(!Path::new(&started.folder).join("received").exists());
    if provider == Provider::Codex {
        call(Action::Verify {
            challenge: "00000000-0000-0000-0000-000000000000".into(),
        })?;
        let refused = wait_for(h, &session, Phase::Failed)?;
        assert!(refused.target(&session).is_none());
        assert!(refused.error.contains("did not match"));
    }
    let challenge = terminator_core::id();
    call(Action::Verify {
        challenge: challenge.clone(),
    })?;
    let ready = wait_for(h, &session, Phase::Ready)?;
    assert_eq!(ready.reply, format!("PONG {challenge}"));
    let target = ready.target(&session).context("Unverified agent")?;
    assert_eq!((&target.model, target.transport), (&model, transport));
    Ok(target)
}

#[test]
#[ignore = "Requires mosh-client, mosh-server, Python 3 and built workspace binaries"]
fn loopback_remote_agents() -> Result<()> {
    let exe = std::env::current_exe()?;
    let bin = exe.parent().unwrap().parent().unwrap();
    let mut h = Harness::configured(Some(bin.join("terminator-daemon")), false)?;
    let tools = h.root.join("tools");
    fs::create_dir(&tools)?;
    for name in ["ssh", "codex", "claude", "git"] {
        let file = tools.join(name);
        fs::write(&file, FIXTURE)?;
        fs::set_permissions(file, fs::Permissions::from_mode(0o700))?;
    }
    h.env.insert(
        "PATH".into(),
        format!("{}:{}", tools.display(), std::env::var("PATH")?),
    );
    h.env.insert("HOME".into(), h.root.display().to_string());
    h.restart()?;
    let project = h.project("checkout")?;
    let root = h.root.join("checkout");
    git(&root, &["init"])?;
    git(
        &root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "--allow-empty",
            "-m",
            "base",
        ],
    )?;
    fs::create_dir_all(root.join(flow::FLOW_DIR))?;
    fs::write(flow::files::path_of(&root, "demo")?, FLOW)?;
    let flow = flow::parse(FLOW)?;
    let one = connect(&h, &root, "agent-one.invalid", Provider::Codex)?;
    let two = connect(&h, &root, "agent-two.invalid", Provider::Claude)?;
    assert_ne!(one.folder, two.folder);
    let assignments = Assignments {
        digest: flow::machines::digest(&flow).map_err(anyhow::Error::msg)?,
        targets: [("one".into(), one), ("two".into(), two)].into(),
    };
    let mut runner = launch(&h, bin, (id(&project), "both"), &assignments)?;
    let status = wait_child(&mut runner.0, Duration::from_secs(40))?;
    let dir = h.root.join(flow::RUN_DIR).join("both");
    let state = flow::control::read_state(&dir)?;
    ensure!(status.success(), "{state:?}");
    verify_results(&state, &assignments)?;
    let mut one = assignments.targets["one"].clone();
    let two = &assignments.targets["two"];
    checks::verify_refusals(&h, &one)?;
    checks::verify_slow_git(&h, &one)?;
    checks::verify_after_commit(&h, &one)?;
    checks::verify_isolation(&h, &root, &mut one)?;
    checks::verify_paste(&h, two)?;
    checks::verify_start_and_exit(&h, bin, id(&project), &one)?;
    Ok(())
}

fn launch(
    h: &Harness,
    bin: &Path,
    (project, run): (&str, &str),
    assignments: &Assignments,
) -> Result<Process> {
    let mut command = std::process::Command::new(bin.join("terminator-hook"));
    command
        .envs(&h.env)
        .env_remove("TERMINATOR_SESSION_ID")
        .env_remove("TERMINATOR_SESSION_TOKEN")
        .env_remove("TERMINATOR_RUNTIME_DIR");
    Ok(Process(
        command
            .args([
                "flow",
                "run",
                project,
                "demo",
                "--run",
                run,
                "--end-on-failure",
                "--machines",
                &serde_json::to_string(assignments)?,
            ])
            .stdin(Stdio::null())
            .spawn()?,
    ))
}

fn verify_results(state: &flow::RunState, assignments: &Assignments) -> Result<()> {
    assert_eq!(state.status("local"), flow::StepStatus::Done);
    assert!(
        state
            .steps
            .get("local")
            .context("missing local step")?
            .remote
            .is_none()
    );
    for (name, target) in &assignments.targets {
        let step = state.steps.get(name).context("missing remote step")?;
        assert_eq!(step.status, flow::StepStatus::Done);
        assert_eq!(step.session.as_ref(), Some(&target.session));
        let mut expected = format!("{} result", target.provider.command());
        if target.provider == Provider::Codex {
            expected.push_str(&"x".repeat(4080));
            expected.push_str("tail");
        }
        assert_eq!(step.note.as_ref(), Some(&expected));
        assert_eq!(
            fs::read_to_string(Path::new(&target.folder).join("received"))?
                .lines()
                .count(),
            1
        );
        assert!(
            step.remote
                .as_ref()
                .unwrap()
                .result
                .as_ref()
                .unwrap()
                .is_file()
        );
    }
    Ok(())
}
