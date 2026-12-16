//! Worktrees page rows of task worktrees on SSH hosts: branch, last commit
//! and dirty state, read over SSH by the daemon (`WorktreeSummary`), off
//! the GUI thread. Read-only: Apply to source and Remove stay local.
use super::PROBE_REFRESH;
use super::page::age;
use crate::*;
use std::collections::HashMap;
use std::time::Instant;
use terminator_core::remote::{Operation, Reply, worktree::Summary};

/// The newest summary of each SSH project, by project id.
#[derive(Default)]
pub(crate) struct RemoteSummaries {
    asked: HashMap<String, Instant>,
    done: HashMap<String, Result<Summary, String>>,
}

/// One remote row, gathered before painting.
struct RemoteRow {
    project: String,
    title: String,
    location: String,
    detail: String,
}

/// `last commit 3h ago · subject · dirty`, or what is not known yet.
fn remote_detail(summary: Option<&Result<Summary, String>>, now: u64) -> String {
    match summary {
        None => "Reading over SSH…".into(),
        Some(Err(error)) => format!("Cannot read: {error}"),
        Some(Ok(git)) => {
            let mut parts = Vec::new();
            if git.time > 0 {
                parts.push(format!("last commit {}", age(git.time, now)));
            }
            if !git.subject.is_empty() {
                parts.push(git.subject.clone());
            }
            parts.push(
                if git.dirty {
                    "uncommitted changes"
                } else {
                    "clean"
                }
                .into(),
            );
            parts.join("  ·  ")
        }
    }
}

impl super::Cleanup {
    pub(crate) fn remote_summary(&self, project: &str) -> Option<&Result<Summary, String>> {
        self.remote.done.get(project)
    }
}

impl App {
    /// Asks the daemon for `project`'s summary when due, or now with `force`.
    pub(crate) fn ask_remote_summary(&mut self, project: &str, force: bool) {
        if !self.has_ssh_worktrees() {
            return;
        }
        let now = Instant::now();
        let remote = &mut self.git_extras.cleanup.remote;
        let due = force
            || remote
                .asked
                .get(project)
                .is_none_or(|at| now.saturating_duration_since(*at) >= PROBE_REFRESH);
        if !due {
            return;
        }
        if force {
            remote.done.remove(project);
        }
        remote.asked.insert(project.to_owned(), now);
        let _ = self.jobs.send(Job::RemoteRead {
            project: project.to_owned(),
            operation: Operation::WorktreeSummary,
        });
    }

    /// Takes a summary reply. Returns false for any other reply. A failed
    /// read only shows on its row: it opens no sign-in or host-key prompt.
    pub(crate) fn apply_remote_summary(
        &mut self,
        project: &str,
        operation: &Operation,
        result: &Result<Reply, crate::remote_ui::Failure>,
    ) -> bool {
        if *operation != Operation::WorktreeSummary {
            return false;
        }
        let summary = match result {
            Ok(Reply::WorktreeSummary(summary)) => Ok(summary.clone()),
            Ok(_) => Err("Unexpected SSH reply".to_owned()),
            Err(failure) => Err(failure.text.clone()),
        };
        self.git_extras
            .cleanup
            .remote
            .done
            .insert(project.to_owned(), summary);
        true
    }

    /// SSH projects that New task made: their identity path has a task base.
    fn remote_task_rows(&mut self) -> Vec<RemoteRow> {
        let projects: Vec<_> = self
            .state
            .remote_projects
            .iter()
            .filter(|p| self.preferences.task_bases.contains_key(&p.identity_path()))
            .cloned()
            .collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        projects
            .into_iter()
            .map(|project| {
                self.ask_remote_summary(&project.id, false);
                let summary = self.git_extras.cleanup.remote_summary(&project.id);
                let branch = summary
                    .and_then(|s| s.as_ref().ok())
                    .and_then(|s| s.branch.clone());
                RemoteRow {
                    title: branch.unwrap_or_else(|| project.name.clone()),
                    location: project.label(),
                    detail: remote_detail(summary, now),
                    project: project.id,
                }
            })
            .collect()
    }

    /// Paints the remote rows under the local ones.
    pub(super) fn remote_rows_ui(&mut self, ui: &mut egui::Ui) {
        let rows = self.remote_task_rows();
        for row in &rows {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("SSH").small().strong());
                if ui.link(&row.title).on_hover_text(&row.location).clicked() {
                    self.select_project(row.project.clone());
                    self.close_center_page(&CenterPage::Worktrees);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("Apply to source and Remove: use a terminal on the host");
                });
            });
            ui.weak(egui::RichText::new(&row.detail).small());
            ui.separator();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_row_detail_says_what_is_known() {
        assert_eq!(remote_detail(None, 0), "Reading over SSH…");
        let failed = Err("Not a Git checkout".to_owned());
        assert_eq!(
            remote_detail(Some(&failed), 0),
            "Cannot read: Not a Git checkout"
        );
        let git = Ok(Summary {
            branch: Some("terminator/fix".into()),
            time: 1000,
            subject: "Fix login".into(),
            dirty: true,
            ..Summary::default()
        });
        assert_eq!(
            remote_detail(Some(&git), 1000 + 7200),
            "last commit 2h ago  ·  Fix login  ·  uncommitted changes"
        );
    }
}
