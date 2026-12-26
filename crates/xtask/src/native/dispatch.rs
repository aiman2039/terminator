use super::super::harness::{Harness, Process, artifacts, id, session_ids, wait_child};
use super::cases_agents::{
    agent_wheel, agent_wheel_legacy, agent_wheel_live, scrolling, scrolling_bounded,
};
use super::cases_editor::{cleanup, editor_lifecycle, file_close, focus_close, inline_rename};
use super::cases_gui::{browser, control, external, images, terminal_actions};
use super::cases_startup::{native_rename, smoke, split_file_opening, workspace_tabs};
use anyhow::{Context, Result, anyhow, ensure};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Child, time::Duration};
#[derive(Clone)]
pub struct Options {
    pub scale: f32,
    pub narrow: bool,
    pub output: PathBuf,
    pub sessions: usize,
    pub seconds: u64,
    pub jobs: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            scale: 1.0,
            narrow: false,
            output: artifacts().join("native"),
            sessions: 50,
            seconds: 5,
            jobs: 8,
        }
    }
}
/// The harness and options shared by every step of one native case.
#[derive(Clone, Copy)]
pub(crate) struct Case<'a> {
    pub h: &'a Harness,
    pub o: &'a Options,
}
/// One native GUI capture: the fixture actions to replay and when to take the screenshot.
pub(crate) struct CaptureInput<'a> {
    pub h: &'a Harness,
    pub opts: &'a Options,
    pub name: &'a str,
    pub actions: Value,
    pub after: u64,
}
pub(crate) fn capture(
    input: CaptureInput<'_>,
    during: impl FnOnce(&mut Child) -> Result<()>,
) -> Result<String> {
    let CaptureInput {
        h,
        opts,
        name,
        actions,
        after,
    } = input;
    let directory = std::path::absolute(&opts.output)?;
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{name}.png"));
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let logpath = directory.join(format!("{name}.log"));
    let log = fs::File::create(&logpath)?;
    let mut command = h.command("terminator");
    command
        .env("TERMINATOR_CAPTURE_PATH", &path)
        .env("TERMINATOR_CAPTURE_AFTER_MS", after.to_string())
        .env("TERMINATOR_TEST_SCALE", opts.scale.to_string())
        .env("TERMINATOR_TEST_ACTIONS", actions.to_string());
    if opts.narrow {
        command.env("TERMINATOR_TEST_NARROW", "1");
    } else {
        command.env_remove("TERMINATOR_TEST_NARROW");
    }
    command.stdout(log.try_clone()?).stderr(log);
    let mut gui = Process(command.spawn()?);
    if let Err(error) = during(&mut gui.0) {
        return Err(error.context(fs::read_to_string(&logpath).unwrap_or_default()));
    }
    let status = wait_child(
        &mut gui.0,
        Duration::from_millis(after.saturating_add(20000)),
    )
    .with_context(|| fs::read_to_string(&logpath).unwrap_or_default())?;
    let logs = fs::read_to_string(logpath)?;
    ensure!(status.success(), "GUI failed: {logs}");
    for action in actions.as_array().unwrap() {
        ensure!(
            logs.contains(&format!(
                "Fixture action: {}",
                action["target"].as_str().unwrap()
            )),
            "Action was not reached: {action}; {logs}"
        );
    }
    ensure!(
        logs.contains("Native fixture captured") && path.metadata()?.len() > 1000,
        "Missing fresh native capture"
    );
    Ok(logs)
}
pub(crate) fn plain(input: CaptureInput<'_>) -> Result<String> {
    capture(input, |_| Ok(()))
}
/// Like `plain`, but the case ends as soon as `done` holds instead of at
/// `after`, which stays the upper bound. The driver writes a marker once the
/// daemon state passes; a final check action waits for it and captures.
pub(crate) fn capture_when(
    input: CaptureInput<'_>,
    done: impl FnMut(&Value) -> bool,
) -> Result<String> {
    capture_when_with(input, done, |_| Ok(()))
}

pub(crate) fn capture_when_with(
    mut input: CaptureInput<'_>,
    done: impl FnMut(&Value) -> bool,
    during: impl FnOnce(&mut Child) -> Result<()>,
) -> Result<String> {
    let h = input.h;
    let marker = h.root.join(format!("fixture-{}.done", input.name));
    if marker.exists() {
        fs::remove_file(&marker)?;
    }
    input
        .actions
        .as_array_mut()
        .context("Fixture actions are not a list")?
        .push(json!({
            "target":"fixture-done","check":true,"capture":true,
            "wait":{"file":{"path":marker}}
        }));
    let seconds = input.after.div_ceil(1000).saturating_add(10);
    capture(input, |gui| {
        during(gui)?;
        h.wait(done, seconds)?;
        fs::write(&marker, "")?;
        Ok(())
    })
}
/// Actions that each wait for their target to hold still instead of a time.
pub(crate) fn waiting(actions: Value) -> Value {
    let mut actions = actions;
    for action in actions.as_array_mut().into_iter().flatten() {
        if let Some(action) = action.as_object_mut() {
            action.remove("at_ms");
            action.entry("wait").or_insert_with(|| json!({}));
        }
    }
    actions
}
pub(crate) fn prefs(h: &Harness) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(
        h.root.join("ui-preferences.json"),
    )?)?)
}
pub(crate) fn save_prefs(h: &Harness, value: &Value) -> Result<()> {
    fs::write(
        h.root.join("ui-preferences.json"),
        serde_json::to_vec_pretty(value)?,
    )?;
    Ok(())
}
pub(crate) fn setup(name: &str) -> Result<(Harness, Value, Vec<Value>, PathBuf)> {
    let h = Harness::new()?;
    h.setup()?;
    let p = h.project(name)?;
    let root = PathBuf::from(
        p.get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("missing project path"))?,
    );
    let sessions = (0..6).map(|_| h.shell(&p)).collect::<Result<Vec<_>>>()?;
    h.layout(&p, &sessions)?;
    Ok((h, p, sessions, root))
}
pub fn run(case: &str, opts: Options) -> Result<()> {
    validate(case, &opts)?;
    let cases = selected_cases(case);
    ensure!(
        cases.len() == 1 || !crate::harness::fixture_visible() || opts.jobs == 1,
        "Visible GUI suites require --jobs 1; parallel workers require quiet fixtures"
    );
    let workers = opts.jobs.min(cases.len());
    println!("Running {} GUI cases with {workers} worker(s)", cases.len());
    let results = run_cases(&cases, &opts, workers)?;
    let mut failures = Vec::new();
    for (case, result) in results {
        let Err(first) = result else {
            continue;
        };
        if workers == 1 {
            failures.push(format!("{case}: {first:#}"));
            continue;
        }
        // Parallel fixtures share CPU with each other, so their timed
        // waits can expire under load. A failed case runs once more alone;
        // it fails only when the serial run fails too.
        println!("Retrying native {case} alone after a parallel failure: {first:#}");
        if let Err(error) = run_case(case, opts.clone()) {
            failures.push(format!(
                "{case}: {error:#}\n(parallel run also failed: {first:#})"
            ));
        }
    }
    ensure!(
        failures.is_empty(),
        "GUI failures:\n{}",
        failures.join("\n")
    );
    Ok(())
}

fn validate(case: &str, opts: &Options) -> Result<()> {
    ensure!(
        (1..=16).contains(&opts.jobs),
        "GUI jobs must be between 1 and 16"
    );
    ensure!(
        !cfg!(target_os = "macos")
            || !matches!(case, "window-controls" | "float-window")
            || crate::harness::fixture_visible(),
        "{case} needs a visible macOS desktop. Set TERMINATOR_FIXTURE_VISIBLE=1 on a VM or dedicated runner"
    );
    ensure!(
        crate::harness::fixture_visible()
            || !cfg!(target_os = "macos")
            || std::env::var("TERMINATOR_FIXTURE_RENDERER")
                .is_ok_and(|renderer| renderer == "glow")
            || std::env::var_os("TERMINATOR_FIXTURE_RENDERER").is_none(),
        "Quiet macOS GUI fixtures require Glow. Use TERMINATOR_FIXTURE_VISIBLE=1 for an explicit renderer test on a dedicated desktop"
    );
    ensure!(
        (1.0..=2.0).contains(&opts.scale),
        "Scale must be between 1 and 2"
    );
    ensure!(
        (3..=60).contains(&opts.seconds) || (case == "responsiveness" && opts.seconds <= 1800),
        "Native duration must be 3–60 seconds"
    );
    Ok(())
}

fn selected_cases(case: &str) -> Vec<&str> {
    if case != "all" {
        return vec![case];
    }
    vec![
        "smoke",
        "workspace-tabs",
        "scrolling-bounded",
        "split-file-opening",
        "markdown",
        "markdown-busy",
        "project-sidebar",
        "agent-sidebar",
        "inline-rename",
        "ide-rename",
        "editor-lifecycle",
        "file-close",
        "focus-editor-close",
        "ui-cleanup",
        "external-editor",
        "images",
        "browser",
        "control",
        "terminal-actions",
        "hover-menu",
        "reviews",
        "diff-hunks",
        "file-reuse",
        "legacy-diff",
    ]
}

fn run_cases<'a>(
    cases: &'a [&'a str],
    opts: &Options,
    workers: usize,
) -> Result<Vec<(&'a &'a str, Result<()>)>> {
    if workers == 1 {
        // Keep native desktop APIs on the calling thread for serial runs.
        return Ok(cases
            .iter()
            .map(|case| (case, run_case(case, opts.clone())))
            .collect::<Vec<_>>());
    }
    Ok(rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build()?
        .install(|| {
            cases
                .par_iter()
                .map(|case| (case, run_case(case, opts.clone())))
                .collect::<Vec<_>>()
        }))
}

fn run_case(case: &str, mut opts: Options) -> Result<()> {
    opts.output = opts.output.join(case);
    println!("Running native {case}");
    match case {
        "smoke" => smoke(&opts)?,
        "codex-live" => super::codex::run(&opts)?,
        "launch" => super::launch::run(&opts)?,
        "folder-access" => super::folder_access::run(&opts)?,
        "idle-close" => super::idle_close::run(&opts)?,
        "scrolling" => scrolling(&opts)?,
        "scrolling-bounded" => scrolling_bounded(&opts)?,
        "agent-wheel" => agent_wheel(&opts)?,
        "agent-wheel-legacy" => agent_wheel_legacy(&opts)?,
        "agent-wheel-live" => agent_wheel_live(&opts)?,
        "control" => control(&opts)?,
        "workspace-tabs" => workspace_tabs(&opts)?,
        "native-rename" => native_rename(&opts)?,
        "split-file-opening" => split_file_opening(&opts)?,
        "float-window" => super::float::run(&opts)?,
        "markdown" => super::markdown::run(&opts)?,
        "markdown-busy" => super::markdown::busy(&opts)?,
        "updates" => super::updates::run(&opts)?,
        "installation" => super::installation::run(&opts)?,
        "generations" => super::generations::run(&opts)?,
        "project-sidebar" => super::projects::run(&opts)?,
        "agent-sidebar" => super::agents::run(&opts)?,
        "pane-close" => pane_close(&opts)?,
        "popup" => popup(&opts)?,
        "inline-rename" => inline_rename(&opts)?,
        "ide-rename" => super::cases_editor::ide_rename(&opts)?,
        "editor-lifecycle" => editor_lifecycle(&opts)?,
        "file-close" => file_close(&opts)?,
        "focus-editor-close" => focus_close(&opts)?,
        "ui-cleanup" => cleanup(&opts)?,
        "external-editor" => external(&opts)?,
        "images" => images(&opts)?,
        "responsiveness" => super::responsiveness::run(&opts)?,
        "browser" => browser(&opts)?,
        "terminal-actions" | "ui-flat" | "ui-plan3" => terminal_actions(&opts)?,
        "reviews" => super::reviews::run(&opts)?,
        "diff-hunks" => super::reviews::hunks(&opts)?,
        "file-reuse" => super::reviews::file_reuse(&opts)?,
        "legacy-diff" => super::reviews::legacy(&opts)?,
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        "window-controls" => super::windows::run(&opts)?,
        #[cfg(windows)]
        "window-controls" => {
            anyhow::bail!("window-controls needs a macOS or X11 desktop driver")
        }
        "renderer-perf" => super::renderer_perf::run(&opts)?,
        "hover-menu" => super::hover_menu::run(&opts)?,
        "ssh-hostkey" => super::ssh_hostkey::run(&opts)?,
        "vnc" => super::vnc::run(&opts)?,
        "ui-review" => super::ui_review::run(&opts)?,
        "feature-review" => super::feature_review::run(&opts)?,
        "swarm" => super::swarm_review::run(&opts)?,
        _ => anyhow::bail!("Unknown native fixture: {case}"),
    }
    println!(
        "{}",
        json!({"fixture":case,"passed":true,"scale":opts.scale,"narrow":opts.narrow,"captures":opts.output})
    );
    Ok(())
}

fn pane_close(opts: &Options) -> Result<()> {
    let (h, _, originals, _) = setup("pane-close")?;
    let first = originals.first().ok_or_else(|| anyhow!("missing pane"))?;
    let target = format!("pane-close:{}", id(first));
    plain(CaptureInput {
        h: &h,
        opts,
        name: "confirmation",
        actions: json!([
            {"at_ms":1100,"target":target}
        ]),
        after: 2500,
    })?;
    h.assert_pids(&originals)?;
    plain(CaptureInput {
        h: &h,
        opts,
        name: "backgrounded",
        actions: json!([
            {"at_ms":1100,"target":target},
            {"at_ms":1800,"target":"close-session-keep"}
        ]),
        after: 3000,
    })?;
    let state = h.state()?;
    let remaining = session_ids(
        state
            .get("projects")
            .and_then(|projects| projects.get(0))
            .and_then(|project| project.get("layout"))
            .ok_or_else(|| anyhow!("missing projects[0].layout"))?,
    );
    ensure!(
        remaining.len() == originals.len().saturating_sub(1)
            && !remaining.contains(&id(first).to_owned()),
        "Pane close removed the wrong session"
    );
    h.assert_pids(&originals)
}

fn popup(opts: &Options) -> Result<()> {
    let (h, _, originals, _) = setup("popup")?;
    plain(CaptureInput {
        h: &h,
        opts,
        name: "shell-close-dialog",
        actions: json!([
            {"at_ms":1100,"target":"workspace-close:Terminal 1"}
        ]),
        after: 3000,
    })?;
    plain(CaptureInput {
        h: &h,
        opts,
        name: "more-tools",
        actions: json!([{"at_ms":1000,"target":"stripe-left-More"}]),
        after: 2200,
    })?;
    plain(CaptureInput {
        h: &h,
        opts,
        name: "pinned-tools",
        actions: json!([
            {"at_ms":1000,"target":"stripe-left-More"},
            {"at_ms":1400,"target":"Pinned tools","hover":true},
            {"at_ms":2000,"target":"stripe-pin:History"}
        ]),
        after: 2700,
    })?;
    ensure!(
        prefs(&h)?
            .get("left_tool_pins")
            .and_then(Value::as_array)
            .is_some_and(|pins| pins.iter().any(|pin| pin == "History")),
        "Pin choice was not saved"
    );
    plain(CaptureInput {
        h: &h,
        opts,
        name: "pinned-after-restart",
        actions: json!([{"at_ms":1000,"target":"stripe-left-History"}]),
        after: 2200,
    })?;
    h.assert_pids(&originals)
}
