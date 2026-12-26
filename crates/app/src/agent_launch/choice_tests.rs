//! The Agent and Model lists over one command text.
use super::{AgentChoice, ReportedModels, reported_models};
use crate::app::tests::support::painted_text;
use eframe::egui;
use terminator_core::{Agent, AgentState, State, agent_workflow::AgentUsage};

fn state(reports: &[(&str, &str)]) -> State {
    let mut state = State::default();
    for (index, (kind, model)) in reports.iter().enumerate() {
        let id = format!("agent-{index}");
        state.agent_usage.insert(
            id.clone(),
            AgentUsage::new(Some(model), None).expect("usage"),
        );
        state.agents.push(Agent {
            invocation_id: id,
            session_id: "s".into(),
            kind: (*kind).into(),
            provider_session_id: None,
            state: AgentState::Running,
            sequence: None,
            updated: 1,
            resume: None,
            process: None,
            parent_invocation_id: None,
            name: None,
        });
    }
    state
}

/// One Agent list and one Model list in a window that stays the same.
struct Form {
    ctx: egui::Context,
    models: ReportedModels,
    blank: Option<&'static str>,
    command: String,
}

impl Form {
    fn new(command: &str, blank: Option<&'static str>) -> Self {
        Self {
            ctx: egui::Context::default(),
            models: reported_models(&state(&[("claude", "claude-x[1m]")])),
            blank,
            command: command.into(),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(egui::Pos2, String)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let choice = AgentChoice {
                id: egui::Id::unique("choice-test"),
                blank: self.blank,
                width: 240.0,
                reported: &self.models,
            };
            choice.agent_list(ui, &mut self.command);
            choice.model_list(ui, &mut self.command);
            if choice.is_custom(ui, &self.command) {
                ui.label("custom field");
            }
        });
        output.textures_delta.clear();
        painted_text(&output.shapes)
    }

    fn shows(&mut self, label: &str) -> bool {
        self.frame(Vec::new());
        self.frame(Vec::new()).iter().any(|(_, text)| text == label)
    }

    /// Clicks the last painted `label`: a popup paints over the lists.
    fn click(&mut self, label: &str) {
        self.frame(Vec::new());
        let text = self.frame(Vec::new());
        let at = text
            .iter()
            .rev()
            .find(|(_, line)| line == label)
            .unwrap_or_else(|| panic!("{label}: {text:?}"))
            .0;
        let pos = egui::pos2(at.x + 3.0, at.y + 3.0);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }
}

#[test]
fn lists_rewrite_only_the_agent_and_the_model() {
    let mut form = Form::new("claude --permission-mode plan", None);
    form.click("Default");
    form.click("opus");
    assert_eq!(form.command, "claude --model opus --permission-mode plan");
    form.click("opus");
    form.click("claude-x[1m]");
    assert_eq!(
        form.command,
        "claude --model 'claude-x[1m]' --permission-mode plan"
    );
    form.click("claude-x[1m]");
    form.click("Default — from the agent's settings");
    assert_eq!(form.command, "claude --permission-mode plan");
    form.click("Claude Code");
    form.click("Codex");
    assert_eq!(form.command, "codex");
    assert!(form.shows("Default"), "Codex has a Model list");
    form.click("Codex");
    form.click("OpenCode");
    assert_eq!(form.command, "opencode");
    form.click("Default");
    form.click("provider/model");
    form.frame(vec![egui::Event::Text("openai/gpt-x".into())]);
    form.click("Use");
    assert_eq!(form.command, "opencode mini --model openai/gpt-x");
    form.click("OpenCode");
    form.click("Gemini CLI");
    assert_eq!(form.command, "gemini");
    assert!(!form.shows("Default"), "no known model flag");
}

#[test]
fn a_typed_model_is_checked_and_quoted() {
    let mut form = Form::new("codex", None);
    form.click("Default");
    form.click("Type another model name…");
    form.frame(vec![egui::Event::Text("-p".into())]);
    assert!(form.shows("A model name cannot start with - or =."));
    form.click("Use");
    assert_eq!(form.command, "codex");
    let select_all = egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    form.click("-p");
    form.frame(vec![select_all, egui::Event::Text("my model".into())]);
    form.click("Use");
    assert_eq!(form.command, "codex --model 'my model'");
}

#[test]
fn custom_and_blank_commands_keep_their_text() {
    let mut shell = Form::new("cd app && claude", None);
    assert!(shell.shows("Custom command") && shell.shows("custom field"));
    assert!(!shell.shows("Default"));
    assert_eq!(shell.command, "cd app && claude");

    let mut role = Form::new("", Some("Same as the workers"));
    assert!(role.shows("Same as the workers") && !role.shows("custom field"));
    role.click("Same as the workers");
    role.click("Custom command");
    assert!(role.shows("custom field"));
    assert_eq!(role.command, "");
    role.click("Custom command");
    role.click("Claude Code");
    assert_eq!(role.command, "claude");
    assert!(!role.shows("custom field"));
}

#[test]
fn reported_models_are_only_values_that_the_cli_takes() {
    let models = reported_models(&state(&[
        ("claude", "claude-a"),
        ("claude", "claude-a"),
        ("claude", "Opus Display Name"),
        ("claude", "-x"),
        ("codex", "model-b"),
        ("gemini", "model-c"),
    ]));
    let claude: Vec<_> = models["claude"].iter().map(String::as_str).collect();
    assert_eq!(claude, ["claude-a"]);
    assert!(models["codex"].contains("model-b"));
    assert!(!models.contains_key("gemini"), "no known model flag");
}
