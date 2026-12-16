//! New task on an SSH host (`ssh-worktree-v1`): the Where row, the host's
//! Git check and the tmux offer. Git runs on the host only through the
//! daemon's one explicit `SshWorktreeAdd`; nothing is installed there.
use super::worktree_ui::WorktreeDraft;
use crate::*;
use terminator_core::remote::{RemoteProject, worktree as plan};

/// The SSH part of a New task draft.
#[derive(Clone, Debug, Default)]
pub(crate) struct RemoteDraft {
    /// The saved SSH host the task is made on; `None` is Local.
    pub host: Option<String>,
    /// That host's folder when it was picked.
    pub root: String,
    /// The new folder beside `root`.
    pub sibling: String,
    /// The user typed `sibling`; the task name no longer sets it.
    pub sibling_edited: bool,
    /// Save [`plan::tmux_command`] as the new host's Terminal command.
    pub tmux: bool,
    /// The form asks for a Git check of the picked host.
    pub probe: bool,
}

/// The Where choices: `None` is Local (only for a local source project),
/// then each saved SSH host. A daemon without `ssh-worktree-v1` offers
/// Local only.
pub(crate) fn where_choices(
    capabilities: &[String],
    hosts: &[RemoteProject],
    local: bool,
) -> Vec<Option<String>> {
    let remote = capabilities.iter().any(|c| c == plan::CAPABILITY);
    local
        .then_some(None)
        .into_iter()
        .chain(
            hosts
                .iter()
                .filter(|_| remote)
                .map(|host| Some(host.id.clone())),
        )
        .collect()
}

impl RemoteDraft {
    /// Picks `host` (or Local) and asks for its Git check.
    pub(crate) fn pick(&mut self, host: Option<&RemoteProject>, branch: &str) {
        self.host = host.map(|h| h.id.clone());
        self.root = host.map(|h| h.root.clone()).unwrap_or_default();
        self.sibling_edited = false;
        self.tmux = false;
        self.probe = host.is_some();
        self.follow_branch(branch);
    }

    /// The default folder follows the branch until the user edits it.
    pub(crate) fn follow_branch(&mut self, branch: &str) {
        if self.host.is_some() && !self.sibling_edited {
            self.sibling = plan::default_sibling(&self.root, branch.trim());
        }
    }

    /// The daemon request for `draft`, when it is made on a host.
    pub(crate) fn request(&self, draft: &WorktreeDraft) -> Option<plan::AddRequest> {
        Some(plan::AddRequest {
            host: self.host.clone()?,
            root: self.root.clone(),
            branch: draft.branch.trim().to_owned(),
            start: draft.start.trim().to_owned(),
            sibling: self.sibling.trim().to_owned(),
            shell_command: self.tmux.then(|| plan::tmux_command(draft.task.trim())),
        })
    }
}

fn host_label(host: &RemoteProject) -> String {
    format!("SSH · {} ({}:{})", host.name, host.ssh.host, host.root)
}

impl App {
    pub(crate) fn has_ssh_worktrees(&self) -> bool {
        self.state
            .capabilities
            .iter()
            .any(|c| c == plan::CAPABILITY)
    }

    pub(super) fn remote_host(&self, id: &str) -> Option<&RemoteProject> {
        self.state.remote_projects.iter().find(|p| p.id == id)
    }

    /// Why Create cannot run for a host task yet, if it cannot.
    pub(super) fn remote_blocker(&self, draft: &WorktreeDraft) -> Option<String> {
        let host = draft.remote.host.as_deref()?;
        let summary = self.git_extras.cleanup.remote_summary(host);
        match summary {
            None => Some("Checking the host's Git folder…".into()),
            Some(Err(error)) => Some(format!("Not usable: {error}")),
            Some(Ok(_)) => plan::validate(
                &draft.remote.root,
                draft.remote.sibling.trim(),
                draft.branch.trim(),
                draft.start.trim(),
            )
            .err()
            .map(|error| error.to_string()),
        }
    }

    /// The Where row, hidden when Local is the only choice.
    pub(super) fn where_row(&self, ui: &mut egui::Ui, draft: &mut WorktreeDraft) {
        let local = self.state.projects.iter().any(|p| {
            p.id == draft.source && !self.state.remote_projects.iter().any(|r| r.id == p.id)
        });
        let choices = where_choices(&self.state.capabilities, &self.state.remote_projects, local);
        if choices.len() < 2 && draft.remote.host.is_none() {
            return;
        }
        let label = |choice: &Option<String>| match choice {
            None => "Local".to_owned(),
            Some(id) => self
                .remote_host(id)
                .map_or_else(|| "SSH host".into(), host_label),
        };
        settings_controls::settings_row(settings_controls::SettingsRowInput {
            ui,
            label: "Where",
            description: "This computer, or a saved SSH host whose folder is a Git checkout.",
            add_control: |ui| {
                let mut picked = None;
                egui::ComboBox::from_id_salt("task-where")
                    .selected_text(label(&draft.remote.host))
                    .width(360.0)
                    .show_ui(ui, |ui| {
                        for choice in &choices {
                            let on = *choice == draft.remote.host;
                            if ui.selectable_label(on, label(choice)).clicked() && !on {
                                picked = Some(choice.clone());
                            }
                        }
                    });
                if let Some(choice) = picked {
                    let host = choice.as_deref().and_then(|id| self.remote_host(id));
                    draft.remote.pick(host, &draft.branch);
                }
            },
        });
        self.host_rows(ui, draft);
    }

    /// The host's Git check, the new folder and the tmux offer.
    fn host_rows(&self, ui: &mut egui::Ui, draft: &mut WorktreeDraft) {
        let Some(host) = draft
            .remote
            .host
            .as_deref()
            .and_then(|id| self.remote_host(id))
        else {
            return;
        };
        draft.remote.follow_branch(&draft.branch);
        let summary = self.git_extras.cleanup.remote_summary(&host.id);
        match summary {
            None => ui.weak("Checking the host's Git folder…"),
            Some(Err(error)) => ui.colored_label(
                appearance::color(&self.theme.status_failed),
                format!("Cannot use this host: {error}"),
            ),
            Some(Ok(git)) => ui.weak(format!(
                "Git checkout on {}{}",
                git.branch.as_deref().unwrap_or("a detached HEAD"),
                if host.mosh {
                    "; the terminal uses Mosh"
                } else {
                    ""
                }
            )),
        };
        if draft.advanced {
            settings_controls::settings_row(settings_controls::SettingsRowInput {
                ui,
                label: "Host folder",
                description: "New folder beside the host's project folder.",
                add_control: |ui| {
                    let field = ui.add(
                        appearance::singleline(&mut draft.remote.sibling).desired_width(260.0),
                    );
                    if field.changed() {
                        draft.remote.sibling_edited = true;
                    }
                },
            });
        }
        if host.shell_command.is_none() {
            let tmux = summary
                .and_then(|s| s.as_ref().ok())
                .is_some_and(|s| s.tmux);
            self.tmux_offer(ui, draft, tmux);
        }
    }

    /// Without a Terminal command the agent stops when SSH drops. Ticking
    /// the box is the explicit choice to save a tmux command on the new
    /// host entry; nothing is written to the host.
    fn tmux_offer(&self, ui: &mut egui::Ui, draft: &mut WorktreeDraft, tmux: bool) {
        ui.colored_label(
            appearance::color(&self.theme.status_waiting),
            "This host has no Terminal command: the agent stops when the connection drops.",
        );
        let command = plan::tmux_command(draft.task.trim());
        ui.add_enabled_ui(tmux, |ui| {
            ui.checkbox(
                &mut draft.remote.tmux,
                format!("Set the new host's Terminal command to `{command}`"),
            )
        })
        .response
        .on_disabled_hover_text("tmux is not on the host. Terminator never installs it.");
        if !tmux {
            draft.remote.tmux = false;
        }
    }

    /// Starts the Git check the form asked for.
    pub(crate) fn take_remote_probe(&mut self, draft: &mut WorktreeDraft) {
        if !std::mem::take(&mut draft.remote.probe) {
            return;
        }
        if let Some(host) = draft.remote.host.clone() {
            self.ask_remote_summary(&host, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str) -> RemoteProject {
        serde_json::from_str(&format!(
            r#"{{"id":"{id}","name":"{id}","ssh":{{"host":"box"}},"root":"/w/app"}}"#
        ))
        .unwrap()
    }

    #[test]
    fn an_older_daemon_offers_local_only() {
        let hosts = [host("a"), host("b")];
        assert_eq!(where_choices(&[], &hosts, true), vec![None]);
        let caps = [plan::CAPABILITY.to_owned()];
        assert_eq!(
            where_choices(&caps, &hosts, true),
            vec![None, Some("a".into()), Some("b".into())]
        );
        assert_eq!(
            where_choices(&caps, &hosts, false),
            vec![Some("a".into()), Some("b".into())]
        );
    }

    #[test]
    fn picking_a_host_sets_a_sibling_folder_that_follows_the_branch() {
        let mut remote = RemoteDraft::default();
        remote.pick(Some(&host("a")), "terminator/fix");
        assert!(remote.probe);
        assert_eq!(remote.sibling, "/w/terminator-fix");
        remote.follow_branch("terminator/other");
        assert_eq!(remote.sibling, "/w/terminator-other");
        remote.sibling_edited = true;
        remote.follow_branch("terminator/third");
        assert_eq!(remote.sibling, "/w/terminator-other");
        let draft = WorktreeDraft {
            task: "fix it".into(),
            branch: " terminator/fix ".into(),
            start: "HEAD".into(),
            remote: RemoteDraft {
                tmux: true,
                ..remote.clone()
            },
            ..Default::default()
        };
        let request = draft.remote.request(&draft).unwrap();
        assert_eq!(request.branch, "terminator/fix");
        assert_eq!(
            request.shell_command.as_deref(),
            Some("tmux new -A -s fix-it")
        );
        remote.pick(None, "b");
        assert!(remote.host.is_none() && remote.request(&draft).is_none());
    }
}
