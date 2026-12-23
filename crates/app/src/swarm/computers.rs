//! "Workers on each computer" in the New swarm form: the local pool size and
//! how many verified agents of each saved SSH host take tasks.
use super::{NewSwarmDraft, SwarmAct};
use crate::remote::hosts_ui::WorkerHost;
use eframe::egui;
use std::collections::BTreeMap;
use terminator_core::{
    remote::agent::Target,
    swarm::{MAX_WORKERS, placement::MAX_REMOTE_WORKERS},
};

/// The remote agents that Start sends to the runner. An agent that went
/// away since the user chose it is an error, never one worker less.
pub(super) fn picked(
    hosts: &[WorkerHost],
    counts: &BTreeMap<String, usize>,
) -> Result<Vec<Target>, String> {
    let mut out = Vec::new();
    for (id, count) in counts.iter().filter(|(_, count)| **count > 0) {
        let host = hosts.iter().find(|host| host.id == *id);
        let ready = host.map_or(&[][..], |host| host.targets.as_slice());
        if ready.len() < *count {
            return Err(format!(
                "{} has {} of {count} agents ready.",
                host.map_or("A saved host", |host| host.name.as_str()),
                ready.len()
            ));
        }
        out.extend(ready.iter().take(*count).cloned());
    }
    Ok(out)
}

pub(super) fn computers(draft: &NewSwarmDraft) -> String {
    let remote = draft.remote.values().filter(|count| **count > 0).count();
    match remote {
        0 => "This computer".to_owned(),
        n => format!("{} computers", n.saturating_add(1)),
    }
}

pub(super) fn total(draft: &NewSwarmDraft) -> usize {
    let local = usize::try_from(draft.workers).unwrap_or(1);
    draft
        .remote
        .values()
        .fold(local, |sum, count| sum.saturating_add(*count))
}

/// `− N +`. Returns the new number after a click.
fn stepper(
    ui: &mut egui::Ui,
    value: usize,
    (min, max): (usize, usize),
    name: &str,
) -> Option<usize> {
    let mut next = None;
    let less = ui
        .add_enabled(value > min, egui::Button::new("−").small())
        .on_hover_text(format!("One fewer worker on {name}"));
    if less.clicked() {
        next = Some(value.saturating_sub(1));
    }
    ui.strong(value.to_string());
    let more = ui
        .add_enabled(value < max, egui::Button::new("+").small())
        .on_hover_text(format!("One more worker on {name}"));
    if more.clicked() {
        next = Some(value.saturating_add(1));
    }
    next
}

pub(super) fn paint(
    ui: &mut egui::Ui,
    draft: &mut NewSwarmDraft,
    hosts: Option<&[WorkerHost]>,
    act: &mut Option<SwarmAct>,
) {
    ui.strong("Workers on each computer");
    egui::Grid::new("new-swarm-computers")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("This computer");
            ui.weak("Ready");
            ui.horizontal(|ui| {
                let local = usize::try_from(draft.workers).unwrap_or(1);
                let max = usize::try_from(MAX_WORKERS).unwrap_or(1);
                if let Some(next) = stepper(ui, local, (1, max), "this computer") {
                    draft.workers = u32::try_from(next).unwrap_or(1);
                }
            });
            ui.end_row();
            for host in hosts.unwrap_or_default() {
                let used: usize = draft.remote.values().sum();
                let count = draft.remote.get(&host.id).copied().unwrap_or_default();
                let free = MAX_REMOTE_WORKERS.saturating_sub(used);
                let max = host.targets.len().min(count.saturating_add(free));
                ui.label(&host.name);
                let status = if host.targets.len() < count || host.targets.is_empty() {
                    ui.colored_label(ui.visuals().warn_fg_color, &host.status)
                } else {
                    ui.weak(&host.status)
                };
                if let Some(detail) = &host.detail {
                    status.on_hover_text(detail);
                }
                ui.horizontal(|ui| {
                    if let Some(next) = stepper(ui, count, (0, max), &host.name) {
                        draft.remote.insert(host.id.clone(), next);
                    }
                });
                ui.end_row();
            }
        });
    // `None`: this session service has no remote agents.
    if hosts.is_none() {
        return;
    }
    let setup = ui
        .link("Set up remote agents…")
        .on_hover_text("Connect, start and verify agents on your SSH hosts");
    #[cfg(feature = "test-support")]
    crate::diagnostics::record(ui.ctx(), "swarm-remote-setup", setup.rect);
    if setup.clicked() {
        *act = Some(SwarmAct::RemoteSetup);
    }
    if draft.remote.values().any(|count| *count > 0) {
        ui.weak("Start sends task text and results to these agents. They work in their own worktrees with the permissions of the agent on that host. Results stay there: the board shows the folder, branch and commit.");
        ui.weak("The lead runs on this computer. A review runs where the change is, by another agent there that matches the reviewer. If there is none, the review waits for you.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str, agents: usize) -> WorkerHost {
        WorkerHost {
            id: id.into(),
            name: id.into(),
            status: "SSH · Ready".into(),
            detail: None,
            targets: (0..agents)
                .map(|n| {
                    serde_json::from_value(serde_json::json!({
                        "session": format!("{id}-{n}"), "challenge": "c", "host": id,
                        "provider": "claude", "folder": "/w", "head": "h", "thread": "t"
                    }))
                    .unwrap()
                })
                .collect(),
        }
    }

    #[test]
    fn start_takes_the_chosen_number_of_agents_or_none() {
        let hosts = [host("build", 3), host("gpu", 1)];
        let mut counts = BTreeMap::from([("build".to_owned(), 2), ("gpu".to_owned(), 0)]);
        let sessions: Vec<String> = picked(&hosts, &counts)
            .unwrap()
            .into_iter()
            .map(|target| target.session)
            .collect();
        assert_eq!(sessions, ["build-0", "build-1"]);
        counts.insert("gpu".into(), 2);
        assert!(
            picked(&hosts, &counts)
                .unwrap_err()
                .contains("gpu has 1 of 2")
        );
        counts.insert("gpu".into(), 0);
        counts.insert("gone".into(), 1);
        assert!(picked(&hosts, &counts).is_err());
    }

    #[test]
    fn the_form_counts_every_computer() {
        let mut draft = NewSwarmDraft {
            workers: 1,
            ..Default::default()
        };
        assert_eq!(
            (computers(&draft).as_str(), total(&draft)),
            ("This computer", 1)
        );
        draft.remote = BTreeMap::from([("build".to_owned(), 2), ("gpu".to_owned(), 0)]);
        assert_eq!(
            (computers(&draft).as_str(), total(&draft)),
            ("2 computers", 3)
        );
    }
}
