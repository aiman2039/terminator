//! One sidebar row for each swarm, with its task worktrees below it when
//! expanded. A click opens the Agent Swarm board, not the checkout.
use super::*;
use crate::swarm::{Glance, Seen, SwarmWorktrees};
use terminator_core::Project;

/// One row: its label, icon, second line and count.
struct SwarmRow<'a> {
    label: &'a str,
    icon: &'a str,
    detail: &'a [(String, egui::Color32)],
    count: &'a str,
    selected: bool,
}

impl App {
    pub(super) fn swarm_worktrees(
        &mut self,
        ui: &mut egui::Ui,
        parent: &str,
        swarm: &SwarmWorktrees,
    ) {
        let glance = self.swarm_glance(ui.ctx(), &swarm.board);
        let removed = glance == Seen::Removed;
        let glance = match glance {
            Seen::Board(glance) => glance,
            Seen::NotRead | Seen::Removed => Glance::default(),
        };
        let title = match (removed, glance.title.is_empty()) {
            (true, _) => "Removed swarm",
            (_, true) => "Agent swarm",
            _ => glance.title.as_str(),
        };
        let id = egui::Id::unique(("sidebar-swarm-open", &swarm.board));
        // A removed board has only its checkouts left to show.
        let mut open = ui.data(|data| data.get_temp(id)).unwrap_or(removed);
        let names = swarm.tasks.iter().map(|task| task.name.as_str());
        let detail = self.swarm_state_words(&glance, names);
        let selected = swarm
            .tasks
            .iter()
            .any(|task| self.selected.as_ref() == Some(&task.project.id));
        let count = swarm.tasks.len().to_string();
        let row = SwarmRow {
            label: title,
            icon: crate::swarm::SWARM_TAB_ICON,
            detail: &detail,
            count: &count,
            selected: selected && !open,
        };
        let response = ui
            .horizontal(|ui| {
                if self.sidebar_chevron(ui, open, "Show or hide the task worktrees") {
                    open = !open;
                    ui.data_mut(|data| data.insert_temp(id, open));
                }
                self.swarm_row(ui, &row)
            })
            .inner
            .on_hover_text(if removed {
                "This swarm board was removed. Its task worktrees are still here."
            } else {
                "Open the Agent Swarm board"
            });
        #[cfg(feature = "test-support")]
        diagnostics::record(
            ui.ctx(),
            &format!("swarm-row:{}", swarm.board),
            response.rect,
        );
        if response.clicked() {
            if removed {
                ui.data_mut(|data| data.insert_temp(id, !open));
            } else {
                self.reveal_swarm(parent, &swarm.board, None);
            }
        }
        if !open {
            return;
        }
        ui.indent(id.with("tasks"), |ui| {
            for item in &swarm.tasks {
                let detail = self.swarm_state_words(&glance, std::iter::once(item.name.as_str()));
                let response = self.swarm_task_row(ui, &item.project, (&item.task, &detail));
                if !response.clicked() {
                    continue;
                }
                if removed {
                    self.open_worktree_card(&item.project);
                } else {
                    self.reveal_swarm(parent, &swarm.board, Some(&item.name));
                }
            }
        });
    }

    /// A task's row. Its menu has the checkout actions.
    fn swarm_task_row(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        (task, state): (&str, &[(String, egui::Color32)]),
    ) -> egui::Response {
        self.ask_worktree_stats(project, self.project_folder_missing(&project.id));
        let git = self.worktree_stats.get(&project.path);
        let mut detail = state.to_vec();
        for (index, part) in self.worktree_detail(project, git).into_iter().enumerate() {
            if index == 0 && !detail.is_empty() {
                detail.push((" · ".to_owned(), appearance::color(&self.theme.secondary)));
            }
            detail.push(part);
        }
        let live = self.sidebar_index().live_counts.get(&project.id).copied();
        let live = live.unwrap_or(0).to_string();
        let row = SwarmRow {
            label: task,
            icon: "GitBranch",
            detail: &detail,
            count: &live,
            selected: self.selected.as_ref() == Some(&project.id),
        };
        let response = self.swarm_row(ui, &row).on_hover_text(format!(
            "{}\nOpens this task on the swarm board. Right-click for its worktree.",
            self.project_location_label(&project.id)
        ));
        #[cfg(feature = "test-support")]
        diagnostics::record(
            ui.ctx(),
            &format!("swarm-task-row:{}", project.id),
            response.rect,
        );
        appearance::context_menu(&response, |ui| self.worktree_card_menu(ui, project));
        response
    }

    fn swarm_row(&self, ui: &mut egui::Ui, row: &SwarmRow<'_>) -> egui::Response {
        let detail: Vec<(&str, egui::Color32)> = row
            .detail
            .iter()
            .map(|(text, color)| (text.as_str(), *color))
            .collect();
        appearance::project_row_with(
            appearance::ProjectRowInput {
                ui,
                label: row.label,
                icon: row.icon,
                color: None,
                selected: row.selected,
                height: if detail.is_empty() {
                    self.theme.row_height()
                } else {
                    appearance::SESSION_ROW_DETAIL_HEIGHT
                },
                trailing: row.count,
                tint: appearance::color(&self.theme.secondary),
            },
            appearance::RowExtras {
                detail: &detail,
                count_pill: true,
                ..appearance::RowExtras::default()
            },
        )
    }
}
