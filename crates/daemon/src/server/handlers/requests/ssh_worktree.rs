//! `SshWorktreeAdd` (`ssh-worktree-v1`).
use anyhow::{Result, bail, ensure};
use std::sync::Arc;
use terminator_core::remote::worktree::{AddRequest, Added};
use terminator_core::*;

use super::super::super::shared::{Shared, relock};

impl Shared {
    /// `coordination` holds the cross-generation lock on entry. Like a local
    /// worktree add, the SSH call runs without it (other requests wait only
    /// 2 s for it); it is held again on success so the caller saves the new
    /// host entry under it.
    pub(super) fn on_ssh_worktree_add(
        self: &Arc<Self>,
        request: &AddRequest,
        coordination: &mut Option<std::fs::File>,
    ) -> Result<Response> {
        drop(coordination.take());
        let source = self.ssh_worktree_source(request)?;
        let commit = self.add_ssh_worktree(&source, request)?;
        let prepared = self.prepare_after_git()?;
        if prepared.early.is_some() {
            bail!(
                "Worktree {} was created on the host, but this session service is no longer active; add it as an SSH host",
                request.sibling
            );
        }
        *coordination = prepared.coordination;
        let project = register(&mut relock(&self.state), &source, request)?;
        Ok(Response::SshWorktree(Added { project, commit }))
    }
}

/// Adds the checkout as a saved SSH host and selects it. An entry with the
/// same connection, folder and terminal settings is reused.
fn register(
    state: &mut State,
    source: &remote::RemoteProject,
    request: &AddRequest,
) -> Result<String> {
    let created = crate::remote::worktree::checkout_project(source, request);
    let existing = state
        .remote_projects
        .iter()
        .find(|p| p.same_variant(&created))
        .map(|p| p.id.clone());
    let id = if let Some(existing) = existing {
        existing
    } else {
        ensure!(state.remote_projects.len() < 256, "Too many SSH projects");
        let id = created.id.clone();
        state.remote_projects.push(created);
        id
    };
    state.selected_project = Some(id.clone());
    state.revision = state.revision.saturating_add(1);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_checkout_is_saved_once_and_selected() {
        let source = remote::RemoteProject {
            id: "src".into(),
            name: "App".into(),
            ssh: ssh::SshOptions {
                host: "box".into(),
                ..Default::default()
            },
            root: "/w/app".into(),
            layout: serde_json::Value::Null,
            group: None,
            forwards: Vec::new(),
            last_connected: 0,
            command_timeout_seconds: None,
            mosh: false,
            shell_command: None,
            mosh_command: None,
            apps_command: None,
        };
        let request = AddRequest {
            host: "src".into(),
            root: "/w/app".into(),
            branch: "terminator/fix".into(),
            start: "HEAD".into(),
            sibling: "/w/terminator-fix".into(),
            shell_command: None,
        };
        let mut state = State {
            remote_projects: vec![source.clone()],
            ..State::default()
        };
        let first = register(&mut state, &source, &request).unwrap();
        let again = register(&mut state, &source, &request).unwrap();
        assert_eq!(first, again);
        assert_eq!(state.remote_projects.len(), 2);
        assert_eq!(state.selected_project.as_deref(), Some(first.as_str()));
    }
}
