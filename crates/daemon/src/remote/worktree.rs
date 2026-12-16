//! New task on an SSH host (`ssh-worktree-v1`): one explicit OpenSSH call
//! runs `git worktree add` beside the host's folder; the new checkout
//! becomes a saved SSH host entry. Removal stays a terminal operation.
use super::*;
use terminator_core::remote::worktree::{self as plan, AddRequest};

/// Read-only branch, last commit and dirty state of `project`'s folder.
pub(super) fn summary(project: &RemoteProject, control: Option<&Path>) -> Result<Reply> {
    let bytes = execute(ExecuteInput {
        project,
        control,
        script: &plan::summary_script(&project.root),
        limit: 16 * 1024,
    })?;
    Ok(Reply::WorktreeSummary(
        plan::parse_summary(&bytes).context("Unexpected Git summary from the SSH host")?,
    ))
}

/// The saved host entry for the new checkout: `source`'s connection and
/// terminal settings with `sibling` as its folder. No layout, forwards or
/// connection time is copied.
pub(crate) fn checkout_project(source: &RemoteProject, request: &AddRequest) -> RemoteProject {
    RemoteProject {
        id: terminator_core::id(),
        name: plan::leaf(&request.sibling).to_owned(),
        root: request.sibling.clone(),
        layout: serde_json::Value::Null,
        forwards: Vec::new(),
        last_connected: 0,
        shell_command: request
            .shell_command
            .clone()
            .or_else(|| source.shell_command.clone()),
        ..source.clone()
    }
}

impl Shared {
    /// The saved host `request.host`, checked against the request. Runs no
    /// SSH.
    pub(crate) fn ssh_worktree_source(&self, request: &AddRequest) -> Result<RemoteProject> {
        let source = relock(&self.state)
            .remote_projects
            .iter()
            .find(|p| p.id == request.host)
            .cloned()
            .context("Unknown SSH project")?;
        ensure!(
            source.root.trim_end_matches('/') == request.root.trim_end_matches('/'),
            "The SSH host's folder changed; open New task again"
        );
        plan::validate(
            &source.root,
            &request.sibling,
            &request.branch,
            &request.start,
        )?;
        checkout_project(&source, request).validate()?;
        Ok(source)
    }

    /// Runs the one `git worktree add` over the host's shared OpenSSH
    /// connection, capped at [`plan::ADD_TIMEOUT`]. Returns the start commit.
    pub(crate) fn add_ssh_worktree(
        &self,
        source: &RemoteProject,
        request: &AddRequest,
    ) -> Result<String> {
        let script = plan::add_script(
            &source.root,
            &request.sibling,
            &request.branch,
            &request.start,
        );
        let control = self.ssh_control(&source.ssh);
        let stdout = execute_within(
            ExecuteInput {
                project: source,
                control: control.as_deref(),
                script: &script,
                limit: 8192,
            },
            plan::ADD_TIMEOUT,
        )?;
        plan::parse_commit(&stdout).context("Git did not report the start commit")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_host_entry_keeps_the_connection_and_terminal_settings() {
        let source = RemoteProject {
            id: "src".into(),
            name: "App".into(),
            ssh: terminator_core::ssh::SshOptions {
                host: "box".into(),
                ..Default::default()
            },
            root: "/w/app".into(),
            layout: serde_json::json!({"tabs": 1}),
            group: Some("Cloud".into()),
            forwards: Vec::new(),
            last_connected: 9,
            command_timeout_seconds: Some(60),
            mosh: true,
            shell_command: None,
            mosh_command: Some("mosh-server new -p 60001".into()),
            apps_command: None,
        };
        let mut request = AddRequest {
            host: "src".into(),
            root: "/w/app".into(),
            branch: "terminator/fix".into(),
            start: "HEAD".into(),
            sibling: "/w/terminator-fix".into(),
            shell_command: None,
        };
        let created = checkout_project(&source, &request);
        assert_ne!(created.id, source.id);
        assert_eq!(created.name, "terminator-fix");
        assert_eq!(created.root, "/w/terminator-fix");
        assert!(!created.same_connection(&source) && created.ssh == source.ssh);
        assert!(created.mosh && created.mosh_command == source.mosh_command);
        assert_eq!(created.group.as_deref(), Some("Cloud"));
        assert_eq!(
            (created.layout, created.last_connected),
            (serde_json::Value::Null, 0)
        );
        request.shell_command = Some("tmux new -A -s fix".into());
        assert_eq!(
            checkout_project(&source, &request).shell_command.as_deref(),
            Some("tmux new -A -s fix")
        );
    }
}
