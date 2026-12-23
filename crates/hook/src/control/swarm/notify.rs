//! Notices for the owner through the lead's terminal: decisions, failed
//! tasks, tasks that wait for the owner, and the end of the board. Each is
//! sent once per runner.
use std::{collections::BTreeSet, path::Path};
use terminator_core::{
    Paths, Request, rpc,
    swarm::{CHANNEL_DECISIONS, Task, TaskFilter, TaskState, db, placement, tasks},
};

#[derive(Default)]
pub(super) struct Notices {
    decisions: BTreeSet<String>,
    failures: BTreeSet<String>,
    held: BTreeSet<String>,
    finished: bool,
}

/// A title and a body.
type Note = (String, String);

impl Notices {
    /// What happened before a resume was already announced.
    pub(super) fn seed(&mut self, dir: &Path) {
        let _ = self.news(dir);
    }

    pub(super) fn send(&mut self, paths: &Paths, dir: &Path, lead: Option<&str>) {
        let notes = self.news(dir);
        let Some(lead) = lead else {
            return;
        };
        for (title, body) in notes {
            let _ = rpc(
                paths,
                Request::TerminalNotify {
                    session: lead.to_owned(),
                    title,
                    body,
                },
            );
        }
    }

    fn news(&mut self, dir: &Path) -> Vec<Note> {
        let Ok(conn) = db::open_db(dir) else {
            return Vec::new();
        };
        let Ok(all) = tasks::list_tasks(&conn, &TaskFilter::default()) else {
            return Vec::new();
        };
        let held: BTreeSet<String> = placement::read_all(&conn)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(key, place)| place.held.then_some(key))
            .collect();
        // A task that is held again earns a new notice.
        self.held.retain(|key| held.contains(key));
        let mut notes = Vec::new();
        for task in &all {
            notes.extend(self.about(task, &held));
        }
        let finished = board_finished(&all);
        if finished && !self.finished {
            let failed = all.iter().filter(|t| t.state == TaskState::Failed).count();
            let name = db::read_config(&conn).map_or_else(|_| String::new(), |config| config.name);
            notes.push((
                format!("Swarm {name} finished"),
                format!("{} tasks ended, {failed} failed.", all.len()),
            ));
        }
        // New work after a finish earns a new notice.
        self.finished = finished;
        notes
    }

    fn about(&mut self, task: &Task, held: &BTreeSet<String>) -> Option<Note> {
        let reason = || task.block_reason.clone().unwrap_or_default();
        match task.state {
            TaskState::Blocked if task.channel == CHANNEL_DECISIONS => {
                self.decisions.insert(task.key.clone()).then(|| {
                    (
                        format!("Swarm decision: {}", task.key),
                        task.block_reason.as_ref().unwrap_or(&task.brief).clone(),
                    )
                })
            }
            TaskState::Blocked if held.contains(&task.key) => self
                .held
                .insert(task.key.clone())
                .then(|| (format!("Swarm task waits for you: {}", task.key), reason())),
            TaskState::Failed => self.failures.insert(task.key.clone()).then(|| {
                (
                    format!("Swarm task failed: {}", task.key),
                    task.result_note.clone().unwrap_or_default(),
                )
            }),
            _ => None,
        }
    }
}

/// True when the board has tasks and every one is done or failed.
fn board_finished(all: &[Task]) -> bool {
    !all.is_empty()
        && all
            .iter()
            .all(|t| matches!(t.state, TaskState::Done | TaskState::Failed))
}
