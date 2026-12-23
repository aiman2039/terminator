//! One saved host on the setup page: its agents, their setup controls, and
//! the hosts that the New swarm form offers.
use super::{App, Monitor, Panel, connect::connect_buttons, worker};
use crate::{
    agent_launch::{AgentChoice, ReportedModels},
    appearance,
};
use eframe::egui;
use std::collections::BTreeMap;
use terminator_core::{
    Session,
    flow::machines::Wanted,
    id,
    remote::{
        RemoteProject,
        agent::{self, Action, Phase, Provider, Target},
    },
};

/// A saved host in the New swarm form.
#[derive(Clone, Debug)]
pub(crate) struct WorkerHost {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) status: String,
    /// The whole problem, when `status` has only its first line.
    pub(crate) detail: Option<String>,
    /// Its verified agents that match the worker role and are free.
    pub(crate) targets: Vec<Target>,
}

impl App {
    /// The hosts with an agent, and those that `counts` already uses.
    /// `None` when the session service has no remote agents.
    pub(crate) fn worker_hosts(
        &self,
        command: &str,
        counts: &BTreeMap<String, usize>,
    ) -> Option<Vec<WorkerHost>> {
        if !self.agents_supported() {
            return None;
        }
        let wanted = Wanted::from_command(command);
        let panel = &self.remote_ui.hosts.agents;
        let ready = self.verified_machines();
        let hosts = self.state.remote_projects.iter().filter_map(|host| {
            let sessions: Vec<&Session> = self
                .state
                .sessions
                .iter()
                .filter(|s| s.project_id == host.id && worker(s))
                .collect();
            if sessions.is_empty()
                && !panel.errors.contains_key(&host.id)
                && counts.get(&host.id).is_none_or(|count| *count == 0)
            {
                return None;
            }
            let targets: Vec<Target> = ready
                .iter()
                .filter(|t| sessions.iter().any(|s| s.id == t.session))
                .filter(|t| wanted.as_ref().is_some_and(|w| w.accepts(t)))
                .cloned()
                .collect();
            let problem = problem(panel, &host.id, &sessions);
            let status = if let Some(first) = targets.first() {
                format!("{} · Ready", first.transport.label())
            } else if let Some(problem) = &problem {
                terminator_core::one_line(problem)
                    .chars()
                    .take(80)
                    .collect()
            } else if ready
                .iter()
                .any(|t| sessions.iter().any(|s| s.id == t.session))
            {
                wanted.as_ref().map_or_else(
                    || "Needs a plain codex or claude worker".to_owned(),
                    |wanted| format!("Needs {}", wanted.label()),
                )
            } else {
                sessions
                    .first()
                    .and_then(|s| panel.sessions.get(&s.id))
                    .map_or("No agent", Monitor::label)
                    .to_owned()
            };
            Some(WorkerHost {
                id: host.id.clone(),
                name: host.name.clone(),
                status,
                detail: problem,
                targets,
            })
        });
        Some(hosts.collect())
    }

    pub(super) fn agent_row(
        &mut self,
        ui: &mut egui::Ui,
        host: &RemoteProject,
        models: &ReportedModels,
    ) {
        let ssh_supported = self.agent_capability(agent::SSH_CAPABILITY);
        ui.separator();
        ui.strong(format!("{} · {}", host.name, host.ssh.authority()));
        ui.weak(&host.root);
        let active: Vec<Session> = self
            .state
            .sessions
            .iter()
            .filter(|s| s.project_id == host.id && worker(s))
            .cloned()
            .collect();
        for session in &active {
            ui.push_id(&session.id, |ui| {
                self.worker_row(ui, (host, session), ssh_supported.then_some(models));
            });
        }
        let panel = &self.remote_ui.hosts.agents;
        if panel.connecting.contains_key(&host.id) {
            ui.weak("Connecting…");
            return;
        }
        if let Some(problem) = panel.errors.get(&host.id) {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let mut picked = None;
        if active.is_empty() {
            if let Some(sid) = panel.created.get(&host.id) {
                let ended = self.state.sessions.iter().find(|s| &s.id == sid);
                ui.weak(if ended.is_some_and(agent::connection_lost) {
                    "The SSH connection was lost. The host finishes a turn that runs, and its flow or swarm still reads the result. Connect again for new work."
                } else {
                    "The agent terminal ended. The host needs Python 3 and, for Mosh, mosh-server and UDP. Connect again to check the connection."
                });
            }
            picked = connect_buttons(ui, host, ssh_supported);
        } else if self.agent_capability(agent::POOL_CAPABILITY) {
            ui.collapsing("Connect another agent", |ui| {
                ui.weak("Each agent has its own worktree on this host and can be one worker of a swarm.");
                picked = connect_buttons(ui, host, ssh_supported);
            });
        }
        if let Some(transport) = picked {
            self.connect_worker(host.clone(), (transport, !active.is_empty()));
        }
    }

    fn worker_row(
        &mut self,
        ui: &mut egui::Ui,
        (host, session): (&RemoteProject, &Session),
        models: Option<&ReportedModels>,
    ) {
        let panel = &mut self.remote_ui.hosts.agents;
        let sid = session.id.clone();
        let monitor = panel.sessions.entry(sid.clone()).or_default();
        let mut open = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(monitor.label());
            let transport = session.remote.as_ref().map_or("", |r| r.transport.label());
            ui.weak(format!("{transport} · Session {sid:.8}"));
            if let Some(at) = monitor.received {
                ui.weak(format!("Last report {}s ago", at.elapsed().as_secs()));
            }
            open = ui.link("Open agent").clicked();
        });
        let action = setup_controls(ui, monitor, models);
        if monitor
            .report
            .as_ref()
            .is_some_and(|r| r.phase == Phase::Failed && r.provider.is_none())
            && ui.link("Open host terminal for setup").clicked()
        {
            self.open_host_terminal(host.id.clone());
        }
        if open {
            self.go_session(&sid);
        }
        if let Some(action) = action {
            self.issue(sid, action);
        }
    }
}

fn problem(panel: &Panel, host: &str, sessions: &[&Session]) -> Option<String> {
    sessions
        .iter()
        .find_map(|s| panel.sessions.get(&s.id)?.error.clone())
        .or_else(|| panel.errors.get(host).cloned())
}

/// The agent and its model for Start. The model is part of the
/// conversation, so it cannot change later.
fn start_controls(
    ui: &mut egui::Ui,
    command: &mut String,
    models: Option<&ReportedModels>,
) -> Option<Action> {
    if command.is_empty() {
        Provider::Codex.command().clone_into(command);
    }
    let mut start = false;
    ui.horizontal_wrapped(|ui| {
        let picked = Wanted::from_command(command).map(|w| w.provider);
        for (provider, name) in [
            (Provider::Codex, "Codex"),
            (Provider::Claude, "Claude Code"),
        ] {
            let chosen = picked == Some(provider);
            if ui.selectable_label(chosen, name).clicked() && !chosen {
                provider.command().clone_into(command);
            }
        }
        if let Some(reported) = models {
            ui.label("Model");
            AgentChoice {
                id: ui.scope_id().with("remote-agent"),
                blank: None,
                width: 220.0,
                reported,
            }
            .model_list(ui, command);
        }
        start = appearance::primary_button(ui, "Start").clicked();
    });
    let wanted = Wanted::from_command(command).filter(|_| start)?;
    Some(Action::Setup {
        provider: wanted.provider,
        model: wanted.model,
    })
}

/// `models` is `None` when the daemon cannot start an agent with a model.
fn setup_controls(
    ui: &mut egui::Ui,
    monitor: &mut Monitor,
    models: Option<&ReportedModels>,
) -> Option<Action> {
    if let Some(error) = &monitor.error {
        ui.colored_label(ui.visuals().warn_fg_color, error);
        if monitor.pending.is_none() && ui.button("Check again").clicked() {
            return Some(Action::Check);
        }
        return None;
    }
    let report = monitor.report.as_ref()?;
    if !report.error.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &report.error);
    }
    if !monitor.fresh() {
        return None;
    }
    ui.weak(format!("Worktree · {}", report.folder));
    let mut action = None;
    if let Some(provider) = report.provider {
        let agent = Wanted {
            provider,
            model: report.model.clone(),
        };
        ui.label(format!("{} · Base {:.10}", agent.label(), report.head));
        if !report.current_head.is_empty() && report.current_head != report.head {
            ui.label(format!("Worktree commit · {:.10}", report.current_head));
        }
        if !report.challenge.is_empty() {
            ui.monospace(format!("PING {}  →  {}", report.challenge, report.reply));
        }
        if !report.result.is_empty() {
            ui.collapsing("Last reply", |ui| {
                ui.label(&report.result);
            });
        }
    }
    ui.add_enabled_ui(monitor.pending.is_none(), |ui| {
        if report.provider.is_none() && report.phase != Phase::SettingUp {
            action = start_controls(ui, &mut monitor.command, models);
        } else if matches!(
            report.phase,
            Phase::Started | Phase::Failed | Phase::Ready | Phase::Done
        ) {
            let label = if report.verified() {
                "Test again"
            } else {
                "Verify agent"
            };
            if appearance::primary_button(ui, label).clicked() {
                action = Some(Action::Verify { challenge: id() });
            }
        }
    });
    action
}
