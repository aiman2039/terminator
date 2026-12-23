//! Screens of the iPhone settings and the recent features, for visual
//! checks: Settings → Notifications (Phone page, iPhone app with a paired
//! fixture device and its scope picker), Settings → Plugins with a local
//! fixture plugin that stays off until Enable, Settings → Dictation, the
//! Devices tool window without devices, a PDF, a Browser tab with Pick
//! element, the Transcript window of a hook-reported agent, the update chip
//! and What's New page, the inbox card with Reply, the clear scrollback
//! question, and New task and New swarm with an SSH host.
//! Nothing records audio, connects a phone or reaches a real host.
use super::{
    CaptureInput, Harness, Options, Result, Value, fs, id, json, plain, prefs, save_prefs, waiting,
};
use std::path::Path;

/// Claude Code conversation id the fixture hook reports.
const CONVERSATION: &str = "fixture-conversation-1";

pub fn run(o: &Options) -> Result<()> {
    let mut h = Harness::new()?;
    seed_relay_device(&h.root)?;
    // The daemon reads paired devices once, at start.
    h.restart()?;
    h.setup()?;
    // The focused terminal must not dismiss the notice of its agent.
    h.update_settings(|settings| {
        settings.insert("dismissal".into(), json!("Manual"));
    })?;
    let project = h.project("feature-review")?;
    let root = Path::new(
        project
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )
    .to_path_buf();
    let sessions = (0..2)
        .map(|_| h.shell(&project))
        .collect::<Result<Vec<_>>>()?;
    h.layout(&project, &sessions)?;
    write_files(&h, &root)?;
    let agent = sessions.first().map(id).unwrap_or_default().to_owned();
    h.rpc(json!({"Hook":hook_event(&agent)}))?;
    // The GUI reads `~/.claude` for the Transcript: give it a fixture HOME.
    let home = h.root.join("home");
    h.env
        .insert("HOME".into(), home.to_string_lossy().into_owned());
    settings_shots(&h, o)?;
    // Before the views: their tabs cover Terminal 1's caption.
    agent_shots(&h, o)?;
    attention_shots(&h, o, &agent)?;
    view_shots(&h, o)?;
    // Last: a new SSH host becomes the selected project, and the Devices
    // tool stays open in the saved sidebar choice.
    add_ssh_host(&h, &root)?;
    shot(
        &h,
        o,
        "new-task",
        // Select the local project first: the SSH host's empty workspace
        // shows a start panel with its own "New task worktree…".
        json!([
            {"target":format!("project-row:{}", id(&project))},
            {"target":format!("project-row:{}", id(&project)),"right_click":true},
            {"target":"New task worktree…"}
        ]),
    )?;
    swarm_shots(&h, o, &project)?;
    set_pref(&h, "left_tool_pins", json!(["Devices"]))?;
    shot(&h, o, "devices", json!([{"target":"stripe-left-Devices"}]))?;
    Ok(())
}

fn set_pref(h: &Harness, name: &str, value: Value) -> Result<()> {
    let mut preferences = prefs(h)?;
    if let Some(object) = preferences.as_object_mut() {
        object.insert(name.into(), value);
    }
    save_prefs(h, &preferences)
}

/// Runs an action by its name in Find Action.
fn find_action(label: &str) -> [Value; 3] {
    [
        // Any target that always shows: the key does not click it.
        json!({"target":"settings","key":"A","command":true,"shift":true}),
        json!({"target":"palette-search","text":label.trim_end_matches('…').to_lowercase()}),
        json!({"target":format!("palette-item:Action  {label}")}),
    ]
}

/// The New swarm form with an SSH host, and the page that sets up its
/// remote agents. No agent starts and no host is reached.
fn swarm_shots(h: &Harness, o: &Options, project: &Value) -> Result<()> {
    let mut actions = vec![json!({"target":format!("project-row:{}", id(project))})];
    actions.extend(find_action("Agent swarm…"));
    actions.push(json!({"target":"swarm-first"}));
    shot(h, o, "new-swarm", Value::Array(actions.clone()))?;
    actions.push(json!({"target":"swarm-remote-setup"}));
    shot(h, o, "remote-agents", Value::Array(actions))?;
    Ok(())
}

/// The update chip and its page, the inbox card with Reply, and the
/// question before the saved scrollback is cleared.
fn attention_shots(h: &Harness, o: &Options, agent: &str) -> Result<()> {
    set_pref(h, "last_seen_version", json!("0.0.1"))?;
    shot(h, o, "whats-new-chip", json!([]))?;
    shot(h, o, "whats-new", json!([{"target":"status-whats-new"}]))?;
    shot(
        h,
        o,
        "clear-scrollback",
        Value::Array(find_action("Clear saved scrollback…").to_vec()),
    )?;
    // Last: the open Agents inbox stays in the saved sidebar choice.
    shot(
        h,
        o,
        "inbox-reply",
        json!([
            {"target":"left-agent-bar"},
            {"target":format!("agent-reply:{agent}"),"hover":true}
        ]),
    )?;
    set_pref(h, "left_agents", json!(false))
}

fn shot(h: &Harness, o: &Options, name: &str, actions: Value) -> Result<String> {
    plain(CaptureInput {
        h,
        opts: o,
        name,
        actions: waiting(actions),
        after: 9000,
    })
}

fn settings_shots(h: &Harness, o: &Options) -> Result<()> {
    for (name, search, scroll) in [
        ("settings-iphone", "iphone", None),
        ("settings-terminal-access", "terminal access", Some(-800.0)),
        ("settings-phone-page", "phone page", None),
    ] {
        let mut actions = vec![
            json!({"target":"settings"}),
            json!({"target":"settings-search"}),
            json!({"target":"settings-search","text":search}),
        ];
        if let Some(scroll) = scroll {
            // Over the card body, above the footer.
            actions.push(
                json!({"target":"settings-apply","hover_offset":[-300.0,-150.0],"scroll":scroll}),
            );
        }
        shot(h, o, name, Value::Array(actions))?;
    }
    for section in ["Plugins", "Dictation"] {
        shot(
            h,
            o,
            &format!("settings-{}", section.to_lowercase()),
            json!([{"target":"settings"},{"target":format!("settings-section:{section}")}]),
        )?;
    }
    Ok(())
}

fn view_shots(h: &Harness, o: &Options) -> Result<()> {
    shot(h, o, "pdf", json!([{"target":"explorer-file:fixture.pdf"}]))?;
    shot(
        h,
        o,
        "browser-pick",
        json!([{"target":"explorer-file:page.html"},{"target":"browser-pick"}]),
    )?;
    Ok(())
}

/// The Transcript of the hook-reported conversation. The prompt composer
/// (and its mic) needs a verified live agent process, which this fixture
/// does not run; composer and dictation unit tests cover it.
fn agent_shots(h: &Harness, o: &Options) -> Result<()> {
    shot(
        h,
        o,
        "transcript",
        json!([
            {"target":"pane-caption:Terminal 1","right_click":true},
            {"target":"Transcript"}
        ]),
    )?;
    Ok(())
}

/// One paired fixture iPhone with the View scope. Its keys are dummies:
/// the relay stays off, so nothing is signed or sent.
fn seed_relay_device(data: &Path) -> Result<()> {
    let devices = json!({"version":1,"devices":[{
        "id":"fixture-device","pub":"AA","name":"Fixture iPhone","created":0,
        "push_key":"AA","scope":"view"
    }]});
    fs::write(
        data.join("relay-devices.json"),
        serde_json::to_vec(&devices)?,
    )?;
    Ok(())
}

fn hook_event(session: &str) -> Value {
    json!({"protocol_version":1,"event_id":"feature-review-waiting","terminal_session_id":session,
        "agent_invocation_id":"feature-review-agent","agent_kind":"claude",
        "provider_session_id":CONVERSATION,"state":"waiting_input","sequence":1,
        "summary":"Agent waits for input","details":"feature review fixture","resume":null})
}

/// The project files and a Claude Code conversation in the GUI's own HOME.
fn write_files(h: &Harness, root: &Path) -> Result<()> {
    fs::write(root.join("fixture.pdf"), pdf())?;
    fs::write(
        root.join("page.html"),
        "<!doctype html><title>Pick fixture</title><h1 id=\"title\">Pick fixture</h1><p>Hello</p>",
    )?;
    // New task needs a Git checkout with a commit.
    super::git(root, &["init", "-q"])?;
    super::git(root, &["config", "user.name", "Fixture"])?;
    super::git(root, &["config", "user.email", "fixture@example.invalid"])?;
    super::git(root, &["add", "."])?;
    super::git(
        root,
        &["-c", "commit.gpgsign=false", "commit", "-qm", "base"],
    )?;
    let projects = h.root.join("home/.claude/projects/-fixture");
    fs::create_dir_all(&projects)?;
    let lines = [
        json!({"type":"user","message":{"role":"user","content":"Explain the fixture"}}),
        json!({"type":"assistant","message":{"role":"assistant","content":[
            {"type":"text","text":"This is a **fixture** conversation."},
            {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}),
        json!({"type":"user","message":{"role":"user","content":[
            {"type":"tool_result","tool_use_id":"t1","content":"fixture.pdf\npage.html"}]}}),
        json!({"type":"assistant","message":{"role":"assistant","content":[
            {"type":"text","text":"Two files."}]}}),
    ];
    let mut text = String::new();
    for line in &lines {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    fs::write(projects.join(format!("{CONVERSATION}.jsonl")), text)?;
    write_plugin(&h.root.join("appearance/plugins/fixture-pack"))
}

/// A local data-only plugin (one theme) in the isolated config folder.
fn write_plugin(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir.join("themes"))?;
    fs::write(
        dir.join("plugin.toml"),
        "id = \"fixture-pack\"\nname = \"Fixture pack\"\nversion = \"1.0.0\"\nterminator_api = \"1\"\n\n[contributes]\nthemes = [\"themes/fixture.toml\"]\n",
    )?;
    fs::write(
        dir.join("themes/fixture.toml"),
        "[appearance]\nwindow = \"#2E3440\"\naccent = \"#88C0D0\"\n",
    )?;
    Ok(())
}

/// A saved SSH host on a closed local port, so New task offers it in the
/// Where row. No connection succeeds.
fn add_ssh_host(h: &Harness, root: &Path) -> Result<()> {
    let mut command = h.command("terminator-hook");
    command
        .args(["ctl", "add-remote-project", "--host", "127.0.0.1"])
        .args(["--port", "9", "--name", "fixture-host", "--root"])
        .arg(root);
    super::output(command)?;
    Ok(())
}

/// A one-page PDF with one line of text.
fn pdf() -> Vec<u8> {
    let content = "BT /F1 24 Tf 72 720 Td (Terminator PDF fixture) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    // Object 0 (the free head) plus the five above.
    let size = objects.len().saturating_add(1);
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (number, object) in (1..).zip(&objects) {
        offsets.push(out.len());
        out.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    out.into_bytes()
}
