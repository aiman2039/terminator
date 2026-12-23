//! The SSH page contains remote agent setup. Session identities come
//! from the daemon, so reopening a window starts no worker or turn.
mod connect;
mod rows;

use crate::{App, agent_launch::reported_models, appearance};
use connect::open;
use eframe::egui;
pub(crate) use rows::WorkerHost;
use std::{
    collections::HashMap,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use terminator_core::{
    Session,
    remote::{
        RemoteProject,
        agent::{self, Action, Phase, Provider, Report, Target, Transport},
    },
};

type Reply<T> = Receiver<Result<T, String>>;

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    connecting: HashMap<String, Reply<String>>,
    created: HashMap<String, String>,
    errors: HashMap<String, String>,
    sessions: HashMap<String, Monitor>,
}

#[derive(Default)]
struct Monitor {
    /// The agent command to start: a provider and its model. Empty is Codex.
    command: String,
    report: Option<Report>,
    pending: Option<Reply<Report>>,
    error: Option<String>,
    checked: Option<Instant>,
    received: Option<Instant>,
}

fn background<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Reply<T> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("remote-agent".into())
        .spawn(move || {
            let _ = tx.send(job());
        });
    rx
}

fn ready<T>(rx: &Reply<T>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Disconnected) => Some(Err("Remote agent check stopped.".into())),
        Err(TryRecvError::Empty) => None,
    }
}

fn worker(session: &Session) -> bool {
    session.lifecycle.live() && session.remote.as_ref().is_some_and(|r| r.agent)
}

impl Monitor {
    fn update(&mut self) {
        let Some(result) = self.pending.as_ref().and_then(ready) else {
            return;
        };
        self.pending = None;
        self.checked = Some(Instant::now());
        match result {
            Ok(report) => {
                self.received = self.checked;
                self.report = Some(report);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn interval(&self) -> Duration {
        let slow = self.error.is_some()
            || self.report.as_ref().is_some_and(|r| {
                !matches!(
                    r.phase,
                    Phase::SettingUp | Phase::Verifying | Phase::Running
                )
            });
        Duration::from_secs(if slow { 10 } else { 1 })
    }

    fn fresh(&self) -> bool {
        self.error.is_none()
            && self
                .received
                .is_some_and(|at| at.elapsed() < Duration::from_secs(20))
    }

    fn label(&self) -> &'static str {
        if self.error.is_some() {
            return "Unknown";
        }
        let Some(report) = &self.report else {
            return "Checking connection…";
        };
        if !self.fresh() {
            return "Checking connection…";
        }
        match report.phase {
            Phase::Connected => "Connected",
            Phase::SettingUp => "Setting up…",
            Phase::Started => "Started",
            Phase::Verifying => "Waiting for reply…",
            Phase::Ready if report.verified() => "Verified",
            Phase::Ready => "Unverified",
            Phase::Running => "Running",
            Phase::Done => "Done",
            Phase::Failed => "Failed",
        }
    }
}

impl App {
    pub(crate) fn open_agent_setup(&mut self) {
        if self.keep_changed_ssh_form() {
            return;
        }
        self.show_ssh_page();
        self.remote_ui.hosts.agents.open = true;
    }

    fn agents_supported(&self) -> bool {
        self.agent_capability(agent::CAPABILITY)
    }

    fn agent_capability(&self, name: &str) -> bool {
        self.connected && self.state.capabilities.iter().any(|s| s == name)
    }

    /// `true`: one more agent on a host that has one.
    fn connect_worker(&mut self, host: RemoteProject, kind: (Transport, bool)) {
        let project = host.id.clone();
        let paths = self.paths.clone();
        let panel = &mut self.remote_ui.hosts.agents;
        panel.errors.remove(&project);
        panel.created.remove(&project);
        panel
            .connecting
            .insert(project, background(move || open(&paths, host, kind)));
    }

    fn issue(&mut self, sid: String, action: Action) {
        let paths = self.paths.clone();
        let monitor = self
            .remote_ui
            .hosts
            .agents
            .sessions
            .entry(sid.clone())
            .or_default();
        if monitor.pending.is_none() {
            if !matches!(action, Action::Check) {
                monitor.report = None;
            }
            monitor.pending = Some(background(move || agent::call(&paths, &sid, action)));
        }
    }

    /// Poll only while a surface showing the agents is open.
    pub(crate) fn poll_remote_agents(&mut self, ctx: &egui::Context) {
        if !self.agents_supported() {
            return;
        }
        let panel = &mut self.remote_ui.hosts.agents;
        panel.connecting.retain(|project, rx| {
            let Some(result) = ready(rx) else { return true };
            match result {
                Ok(sid) => {
                    panel.created.insert(project.clone(), sid);
                }
                Err(problem) => {
                    panel.errors.insert(project.clone(), problem);
                }
            }
            false
        });
        let sessions: Vec<_> = self
            .state
            .sessions
            .iter()
            .filter(|s| worker(s) && terminator_core::now().saturating_sub(s.created) >= 2)
            .map(|s| s.id.clone())
            .collect();
        panel.sessions.retain(|id, _| sessions.contains(id));
        let mut pending = !panel.connecting.is_empty();
        let mut check = vec![];
        for sid in &sessions {
            let monitor = panel.sessions.entry(sid.clone()).or_default();
            monitor.update();
            if monitor.pending.is_some() {
                pending = true;
            } else if monitor
                .checked
                .is_none_or(|last| last.elapsed() >= monitor.interval())
            {
                check.push(sid.clone());
                pending = true;
            }
        }
        for sid in check {
            self.issue(sid, Action::Check);
        }
        if pending || self.state.sessions.iter().any(worker) {
            ctx.request_repaint_after(Duration::from_millis(if pending { 150 } else { 1000 }));
        }
    }

    pub(crate) fn verified_machines(&self) -> Vec<Target> {
        if !self.agents_supported() {
            return vec![];
        }
        let panel = &self.remote_ui.hosts.agents;
        self.state
            .sessions
            .iter()
            .filter_map(|s| {
                let monitor = panel.sessions.get(&s.id).filter(|m| m.fresh())?;
                monitor.report.as_ref()?.target(s)
            })
            .collect()
    }

    pub(crate) fn remote_agent_links(&mut self, ui: &mut egui::Ui, project: Option<&str>) -> bool {
        let mut open = None;
        let mut found = false;
        for s in self.state.sessions.iter().filter(|s| worker(s)) {
            if project.is_some_and(|p| p != s.project_id) {
                continue;
            }
            let Some(meta) = &s.remote else { continue };
            let monitor = self.remote_ui.hosts.agents.sessions.get(&s.id);
            let name = monitor
                .and_then(|m| m.report.as_ref()?.provider)
                .map_or("Agent", Provider::command);
            let status = monitor.map_or("Checking…", Monitor::label);
            let label = format!("{} · {name} · {status}", meta.ssh.host);
            if project.is_none()
                && !label
                    .to_lowercase()
                    .contains(&self.preferences.agents_search.trim().to_lowercase())
            {
                continue;
            }
            found = true;
            if ui
                .link(label)
                .on_hover_text("Open the original agent terminal")
                .clicked()
            {
                open = Some(s.id.clone());
            }
        }
        if let Some(sid) = open {
            self.go_session(&sid);
        }
        found
    }

    pub(super) fn agent_setup(&mut self, ui: &mut egui::Ui) {
        if ui.link("‹ SSH hosts").clicked() {
            self.remote_ui.hosts.agents.open = false;
        }
        ui.heading("Remote agents");
        if !self.agents_supported() {
            ui.weak("Update the session service to use remote agents.");
            return;
        }
        self.poll_remote_agents(ui.ctx());
        ui.label("1  Connect     2  Start an agent     3  Verify the reply");
        ui.weak("Requires Python 3, Git and a signed-in agent on the host. Mosh also requires mosh-server. Start creates a separate worktree. Verify sends a short prompt and can use credit.");
        let hosts = self.state.remote_projects.clone();
        let models = reported_models(&self.state);
        egui::ScrollArea::vertical()
            .id_salt("remote-setup")
            .show(ui, |ui| {
                if hosts.is_empty() {
                    ui.weak("Add a host in SSH hosts first.");
                }
                for host in &hosts {
                    ui.push_id(&host.id, |ui| self.agent_row(ui, host, &models));
                }
                ui.separator();
                ui.weak("In a local project, select Run flow and choose a machine for each step.");
                if appearance::primary_button(ui, "Review flow…").clicked() {
                    self.hide_center_overlay();
                    self.open_flow_picker();
                }
            });
    }
}

#[cfg(test)]
mod tests;
