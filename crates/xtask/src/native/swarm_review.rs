//! The Agent Swarm screens over a board of the real runner. The runner gets
//! the PATH of an app that the desktop starts, and `claude` is a script in
//! `~/.local/bin` of a fixture home: a worker that cannot find it fails the
//! case. No real agent runs.
use super::{
    CaptureInput, Harness, Options, Process, Result, Value, ensure, fs, git, id, json, output,
    plain, waiting,
};
use std::{
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const BOARD: &str = "swarm-1700000000";
const DESKTOP_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// What the fake agent prints before it fails.
const REASON: &str = "Fixture agent found, then failed";
const TASKS: [(&str, &str); 3] = [
    (
        "daemon-ops",
        "Review what a paired phone can make the Mac do",
    ),
    (
        "daemon-trust",
        "Review pairing, trust and transport of the daemon",
    ),
    (
        "ios-content",
        "Review how the iPhone app handles untrusted content",
    ),
];

pub fn run(o: &Options) -> Result<()> {
    let h = Harness::new()?;
    h.setup()?;
    let project = h.project("swarm-review")?;
    let root = project.get("path").and_then(Value::as_str);
    let root = Path::new(root.unwrap_or_default()).to_path_buf();
    git(&root, &["init", "-q"])?;
    git(&root, &["config", "user.name", "Fixture"])?;
    git(&root, &["config", "user.email", "fixture@example.invalid"])?;
    fs::write(root.join("file"), "base\n")?;
    git(&root, &["add", "."])?;
    git(
        &root,
        &["-c", "commit.gpgsign=false", "commit", "-qm", "base"],
    )?;
    for narrow in [false, true] {
        let o = Options {
            narrow,
            ..o.clone()
        };
        let mut actions = open_board(&project);
        actions.push(json!({"target":"swarm-first"}));
        shot(&h, &o, "form", actions)?;
    }
    let mut runner = start_runner(&h, &project)?;
    add_tasks(&h)?;
    let failed = wait_for_failures(&h);
    let stopped = swarm(&h, &["stop", BOARD]);
    let _ = runner.0.wait();
    failed?;
    stopped?;
    for narrow in [false, true] {
        let o = Options {
            narrow,
            ..o.clone()
        };
        let mut actions = open_board(&project);
        shot(&h, &o, "board", actions.clone())?;
        // Only a card in view can be clicked: a narrow pane shows Ready, and
        // only without the decision above it.
        let card = if narrow {
            swarm(&h, &["decide", BOARD, "scope", "Yes"])?;
            "swarm-card:verify"
        } else {
            "swarm-card:daemon-ops"
        };
        actions.push(json!({"target":card}));
        shot(&h, &o, "task", actions)?;
    }
    // The sidebar row opens the board.
    shot(
        &h,
        o,
        "sidebar",
        vec![json!({"target":format!("swarm-row:{BOARD}")})],
    )
}

fn open_board(project: &Value) -> Vec<Value> {
    vec![
        json!({"target":format!("project-row:{}", id(project))}),
        json!({"target":"settings","key":"A","command":true,"shift":true}),
        json!({"target":"palette-search","text":"Agent swarm"}),
        json!({"target":"palette-item:Action  Agent swarm…"}),
    ]
}

fn shot(h: &Harness, o: &Options, name: &str, actions: Vec<Value>) -> Result<()> {
    let name = if o.narrow {
        format!("swarm-{name}-narrow")
    } else {
        format!("swarm-{name}")
    };
    plain(CaptureInput {
        h,
        opts: o,
        name: &name,
        actions: waiting(Value::Array(actions)),
        after: 6000,
    })?;
    Ok(())
}

fn swarm(h: &Harness, args: &[&str]) -> Result<String> {
    let mut command = h.command("terminator-hook");
    command.arg("swarm").args(args);
    Ok(String::from_utf8_lossy(&output(command)?).into_owned())
}

/// `swarm start` as the app runs it, with a fake `claude` in the home.
fn start_runner(h: &Harness, project: &Value) -> Result<Process> {
    let home = h.root.join("home");
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin)?;
    let agent = bin.join("claude");
    fs::write(&agent, format!("#!/bin/sh\necho '{REASON}' >&2\nexit 3\n"))?;
    output({
        let mut chmod = Command::new("chmod");
        chmod.arg("755").arg(&agent);
        chmod
    })?;
    let mut command = h.command("terminator-hook");
    command
        .args(["swarm", "start", "--board", BOARD, "--lead", ""])
        .args(["--goal", "Review the iPhone relay for security issues"])
        .arg("--")
        .arg(id(project))
        .env("HOME", &home)
        .env("SHELL", "/bin/sh")
        .env("PATH", DESKTOP_PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    let mut runner = Process(command.spawn()?);
    let start = Instant::now();
    while swarm(h, &["status", BOARD]).is_err() {
        ensure!(
            runner.0.try_wait()?.is_none(),
            "The swarm runner ended at start"
        );
        ensure!(
            start.elapsed() < Duration::from_secs(20),
            "No swarm board after 20 seconds"
        );
        thread::sleep(Duration::from_millis(200));
    }
    Ok(runner)
}

fn add_tasks(h: &Harness) -> Result<()> {
    let create = |key: &str, text: &str, needs: &[&str]| {
        let mut args = vec!["create", BOARD, "--key", key, "--text", text];
        args.extend(needs.iter().flat_map(|key| ["--needs", *key]));
        swarm(h, &args).map(|_| ())
    };
    for (key, text) in TASKS {
        create(key, text, &[])?;
    }
    let needs = TASKS.map(|(key, _)| key);
    create("verify", "Check each finding and write one report", &needs)?;
    swarm(
        h,
        &[
            "escalate",
            BOARD,
            "--key",
            "scope",
            "--question",
            "Include the browser reply page in this review? Options: Yes | No",
            "--recommendation",
            "Yes",
        ],
    )?;
    Ok(())
}

/// Each worker must reach the fake agent and report its own error.
fn wait_for_failures(h: &Harness) -> Result<()> {
    let start = Instant::now();
    loop {
        let status = swarm(h, &["tasks", BOARD])?;
        if status.matches(REASON).count() >= TASKS.len() {
            return Ok(());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(40),
            "Workers did not reach the agent: {status}"
        );
        thread::sleep(Duration::from_millis(300));
    }
}
