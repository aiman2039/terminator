//! Run-only routing. A saved flow, proposal or layout cannot select a host.
use super::{Draft, Flow, StepKind};
use crate::agents::command::AgentCommand;
use crate::remote::agent::{Provider, Target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Assignments {
    pub digest: String,
    pub targets: BTreeMap<String, Target>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub target: Target,
    pub id: String,
    pub last_report: Option<u64>,
    #[serde(default)]
    pub unknown: bool,
    pub result: Option<std::path::PathBuf>,
}

/// The agent and the model that a step needs from a remote agent. The
/// conversation starts with its model, so both must match exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub provider: Provider,
    /// `None`: the agent's own settings on that host.
    pub model: Option<String>,
}

impl Wanted {
    /// `None` for a command with a path or with flags other than the model.
    #[must_use]
    pub fn from_command(command: &str) -> Option<Self> {
        let agent = AgentCommand::parse(command)?;
        let bare = agent.with_model(None).ok()?;
        Some(Self {
            provider: Provider::from_command(&bare)?,
            model: agent.model,
        })
    }

    #[must_use]
    pub fn accepts(&self, target: &Target) -> bool {
        target.provider == self.provider && target.model == self.model
    }

    #[must_use]
    pub fn label(&self) -> String {
        let name = self.provider.command();
        match &self.model {
            Some(model) => format!("{name} · {model}"),
            None => name.to_owned(),
        }
    }
}

/// What a step that can run on a remote agent needs.
#[must_use]
pub fn wanted(kind: &StepKind) -> Option<Wanted> {
    remote_command(kind).and_then(Wanted::from_command)
}

/// The command of a step that has the form of a remote step.
fn remote_command(kind: &StepKind) -> Option<&str> {
    let StepKind::Command {
        command,
        prompt: Some(prompt),
        race: None,
        cwd: None,
        worktree: None,
    } = kind
    else {
        return None;
    };
    (!prompt.trim().is_empty()).then_some(command)
}

/// A pick gate passes its local worktree to every downstream command.
#[must_use]
pub fn inherits_winner(flow: &Flow, id: &str) -> bool {
    flow.before(id).into_iter().any(|need| {
        matches!(
            flow.step(need).map(|s| &s.kind),
            Some(StepKind::Gate { pick: Some(_), .. })
        )
    })
}

pub fn digest(flow: &Flow) -> Result<String, String> {
    let bytes = serde_json::to_vec(&Draft::from(flow)).map_err(|e| e.to_string())?;
    Ok(crate::local_history::hash(&bytes))
}

impl Turn {
    #[must_use]
    pub fn summary(&self) -> String {
        let age = self.last_report.map_or_else(
            || "No report".into(),
            |t| format!("Last report {}s ago", crate::now().saturating_sub(t)),
        );
        format!(
            "{} · {} · {:.8} · {age}",
            self.target.host,
            self.target.transport.label(),
            self.target.session
        )
    }
}

impl Assignments {
    pub fn validate(&self, flow: &Flow, head: &str) -> Result<(), String> {
        if self.targets.is_empty() {
            return Ok(());
        }
        if self.targets.len() > 16 {
            return Err("Select at most 16 remote agents per run.".into());
        }
        if self.digest != digest(flow)? {
            return Err("Flow changed. Review the assignments again.".into());
        }
        let mut used = BTreeSet::new();
        for (id, target) in &self.targets {
            if inherits_winner(flow, id) {
                return Err(format!(
                    "{id} must run locally to use the winning worktree."
                ));
            }
            let Some(wanted) = flow.step(id).and_then(|step| wanted(&step.kind)) else {
                return Err(format!(
                    "{id} needs a plain codex or claude command with a prompt and no local folder, worktree or race."
                ));
            };
            if !wanted.accepts(target) {
                return Err(format!(
                    "{id} needs {}. The agent on {} is different.",
                    wanted.label(),
                    target.host
                ));
            }
            if head.is_empty() || target.head != head {
                return Err(format!(
                    "{id} on {} has a different base commit.",
                    target.host
                ));
            }
            if !used.insert(&target.session) {
                return Err("Select a separate agent for each remote step.".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{StepRun, StepStatus, parse};

    fn fixture() -> (Flow, Assignments) {
        let flow = parse(
            r#"version = 1
name = "Test"
[[step]]
id = "a"
command = "codex"
prompt = "First"
[[step]]
id = "b"
command = "codex"
prompt = "Second"
"#,
        )
        .unwrap();
        let target = Target {
            session: "session".into(),
            challenge: "challenge".into(),
            host: "host".into(),
            provider: Provider::Codex,
            model: None,
            transport: Default::default(),
            folder: "/work".into(),
            head: "commit".into(),
            thread: "thread".into(),
        };
        let assignments = Assignments {
            digest: digest(&flow).unwrap(),
            targets: [("a".into(), target)].into(),
        };
        (flow, assignments)
    }

    #[test]
    fn remote_bindings_pin_the_flow_provider_checkout_and_session() {
        let (mut flow, mut machines) = fixture();
        assert!(machines.validate(&flow, "commit").is_ok());
        assert!(machines.validate(&flow, "different").is_err());
        flow.rules = Some("New rules".into());
        assert!(machines.validate(&flow, "commit").is_err());
        machines.digest = digest(&flow).unwrap();
        let mut target = machines.targets["a"].clone();
        machines.targets.insert("b".into(), target.clone());
        assert!(machines.validate(&flow, "commit").is_err());
        target.session = "different".into();
        target.provider = Provider::Claude;
        machines.targets.insert("b".into(), target);
        assert!(machines.validate(&flow, "commit").is_err());
    }

    #[test]
    fn remote_steps_cannot_inherit_a_local_race_winner() {
        let flow = parse(
            r#"version = 1
name = "Race"
[[step]]
id = "race"
command = "codex"
count = 2
worktree = "try"
[[step]]
id = "choose"
gate = "Pick winner"
needs = ["race"]
pick = "race"
[[step]]
id = "a"
command = "codex"
prompt = "Review"
needs = ["choose"]
[[step]]
id = "b"
command = "codex"
prompt = "Verify"
needs = ["a"]
"#,
        )
        .unwrap();
        let (_, mut machines) = fixture();
        machines.digest = digest(&flow).unwrap();
        let target = machines.targets.remove("a").unwrap();
        for id in ["a", "b"] {
            machines.targets = [(id.to_owned(), target.clone())].into();
            assert!(
                machines
                    .validate(&flow, "commit")
                    .unwrap_err()
                    .contains("winning worktree")
            );
        }
    }

    #[test]
    fn a_step_runs_only_on_an_agent_that_started_with_its_model() {
        let (mut flow, mut machines) = fixture();
        let target = |model: Option<&str>| Target {
            model: model.map(str::to_owned),
            ..fixture().1.targets["a"].clone()
        };
        machines.targets.insert("a".into(), target(Some("x")));
        // A step without a model needs the host's own default.
        assert!(machines.validate(&flow, "commit").is_err());
        if let StepKind::Command { command, .. } = &mut flow.steps[0].kind {
            *command = "codex -m x".into();
        }
        machines.digest = digest(&flow).unwrap();
        assert!(machines.validate(&flow, "commit").is_ok());
        for model in [None, Some("y")] {
            machines.targets.insert("a".into(), target(model));
            let error = machines.validate(&flow, "commit").unwrap_err();
            assert!(error.contains("needs codex · x"), "{error}");
        }
        for command in ["codex --model x --full-auto", "/bin/codex", "cursor-agent"] {
            assert_eq!(Wanted::from_command(command), None, "{command}");
        }
    }

    #[test]
    fn no_arbitrary_commands_or_remote_retry_after_lost_contact() {
        let (flow, machines) = fixture();
        let mut kind = flow.steps[0].kind.clone();
        if let StepKind::Command { command, .. } = &mut kind {
            *command = "codex --some-flag".into();
        }
        assert_eq!(wanted(&kind), None);
        let step = StepRun {
            status: StepStatus::Cancelled,
            remote: Some(Turn {
                target: machines.targets["a"].clone(),
                id: "turn".into(),
                last_report: None,
                unknown: true,
                result: None,
            }),
            ..StepRun::default()
        };
        assert!(!step.retryable());
    }
}
