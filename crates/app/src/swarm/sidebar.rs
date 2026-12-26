//! Swarm task worktrees in the project sidebar: one row for each swarm in
//! place of a row for each checkout. A click opens the board, or the task on
//! it; the checkout stays in the row's menu.
use super::columns::state_color;
use super::*;
use std::sync::Arc;
use terminator_core::swarm::{
    BoardConfig, TaskFilter, TaskState,
    worktree::{split_worktree_name, worktree_name},
};

/// Longest swarm title.
const MAX_TITLE: usize = 48;
/// A shown swarm is read again after this long, when the sidebar paints.
const GLANCE_EVERY: Duration = Duration::from_secs(3);

/// The user's title, else the start of the goal: a default name is only
/// the board ID.
pub(super) fn board_title(config: &BoardConfig) -> String {
    let goal = terminator_core::one_line(&config.goal);
    if config.name != config.id || goal.is_empty() {
        return config.name.clone();
    }
    if goal.chars().count() <= MAX_TITLE {
        return goal;
    }
    let short: String = goal.chars().take(MAX_TITLE).collect();
    format!("{}…", short.trim_end())
}

/// The task worktrees of one swarm.
#[derive(Debug, PartialEq)]
pub(crate) struct SwarmWorktrees {
    pub(crate) board: String,
    /// The checkout, its worktree name and its task.
    pub(crate) tasks: Vec<SwarmWorktree>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct SwarmWorktree {
    pub(crate) project: Arc<Project>,
    pub(crate) name: String,
    pub(crate) task: String,
}

/// `children` without the swarm worktrees, and those for each swarm.
pub(crate) fn group_swarm_worktrees(
    children: &[Arc<Project>],
) -> (Vec<&Arc<Project>>, Vec<SwarmWorktrees>) {
    let mut others = Vec::new();
    let mut swarms: Vec<SwarmWorktrees> = Vec::new();
    for child in children {
        let folder = child.path.file_name().and_then(|name| name.to_str());
        let name = folder.and_then(|folder| folder.strip_prefix("terminator-"));
        let Some((name, (board, task))) =
            name.and_then(|name| Some((name, split_worktree_name(name)?)))
        else {
            others.push(child);
            continue;
        };
        let item = SwarmWorktree {
            project: Arc::clone(child),
            name: name.to_owned(),
            task: task.to_owned(),
        };
        match swarms.iter_mut().find(|swarm| swarm.board == board) {
            Some(swarm) => swarm.tasks.push(item),
            None => swarms.push(SwarmWorktrees {
                board: board.to_owned(),
                tasks: vec![item],
            }),
        }
    }
    (others, swarms)
}

/// What the sidebar shows of a board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Glance {
    pub(crate) title: String,
    /// Task states by worktree name.
    states: HashMap<String, TaskState>,
}

/// What the sidebar knows of a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    NotRead,
    /// Only the checkouts are left.
    Removed,
    Board(Glance),
}

/// Boards that the sidebar read.
#[derive(Default)]
pub(super) struct Glances {
    read: HashMap<String, (Instant, Seen)>,
    pending: Option<Receiver<(String, Seen)>>,
}

fn read_board_glance(data: &std::path::Path, board: &str) -> Option<Glance> {
    let dir = db::board_dir(data, board).ok()?;
    let conn = db::open_db(&dir).ok()?;
    let config = db::read_config(&conn).ok()?;
    let tasks = tasks::list_tasks(&conn, &TaskFilter::default()).ok()?;
    Some(Glance {
        title: board_title(&config),
        states: tasks
            .into_iter()
            .map(|task| (worktree_name(board, &task.key), task.state))
            .collect(),
    })
}

fn read_glance(data: &std::path::Path, board: &str) -> Seen {
    if db::board_dir(data, board).is_ok_and(|dir| !dir.exists()) {
        return Seen::Removed;
    }
    // A busy or newer board is there, but not readable now.
    read_board_glance(data, board).map_or(Seen::NotRead, Seen::Board)
}

/// The board, and the worktree name of the task, that a sidebar row opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reveal {
    board: String,
    worktree: Option<String>,
}

impl SwarmState {
    #[cfg(all(test, feature = "test-support"))]
    pub(super) fn glance_read(&self, board: &str) -> bool {
        self.glances.read.contains_key(board)
    }

    #[cfg(all(test, feature = "test-support"))]
    pub(super) fn known_glance(&self, board: &str) -> Option<Glance> {
        match &self.glances.read.get(board)?.1 {
            Seen::Board(glance) => Some(glance.clone()),
            _ => None,
        }
    }

    /// Selects what the user opened in the sidebar once its board is read.
    pub(super) fn apply_reveal(&mut self) {
        let Some(reveal) = &self.reveal else {
            return;
        };
        let Some(board) = self.boards.iter().find(|b| b.config.id == reveal.board) else {
            return;
        };
        self.selected_task = reveal.worktree.as_ref().and_then(|name| {
            let named = |task: &&terminator_core::swarm::Task| {
                worktree_name(&reveal.board, &task.key) == *name
            };
            board.tasks.iter().find(named).map(|task| task.key.clone())
        });
        self.selected_board = Some(reveal.board.clone());
        self.reveal = None;
    }
}

impl App {
    /// The last read of `board`, and a new read when it is old.
    pub(crate) fn swarm_glance(&mut self, ctx: &egui::Context, board: &str) -> Seen {
        let glances = &mut self.swarm.glances;
        if let Some(rx) = &glances.pending {
            match rx.try_recv() {
                Ok((id, glance)) => {
                    glances.read.insert(id, (Instant::now(), glance));
                    glances.pending = None;
                }
                Err(TryRecvError::Disconnected) => glances.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let known = glances.read.get(board);
        let due = known.is_none_or(|(at, _)| at.elapsed() >= GLANCE_EVERY);
        let known = known.map_or(Seen::NotRead, |(_, seen)| seen.clone());
        if due && glances.pending.is_none() {
            let (tx, rx) = channel();
            glances.pending = Some(rx);
            let (data, board, ctx) = (self.paths.data.clone(), board.to_owned(), ctx.clone());
            let changed = known.clone();
            std::thread::spawn(move || {
                let glance = read_glance(&data, &board);
                let repaint = changed != glance;
                let _ = tx.send((board, glance));
                if repaint {
                    ctx.request_repaint();
                }
            });
        }
        known
    }

    /// Opens the board of `parent` in its tab; `worktree` names the task to
    /// show.
    pub(crate) fn reveal_swarm(&mut self, parent: &str, board: &str, worktree: Option<&str>) {
        self.select_project(parent.to_owned());
        if self.selected.as_deref() != Some(parent) {
            return;
        }
        self.swarm.new_form.open = false;
        self.swarm.reveal = Some(Reveal {
            board: board.to_owned(),
            worktree: worktree.map(str::to_owned),
        });
        self.swarm.apply_reveal();
        self.open_swarm_board();
    }

    /// Task states of `names` as colored words, for example `2 working`.
    pub(crate) fn swarm_state_words<'a>(
        &self,
        glance: &Glance,
        names: impl Iterator<Item = &'a str>,
    ) -> Vec<(String, egui::Color32)> {
        let states: Vec<TaskState> = names
            .filter_map(|name| glance.states.get(name).copied())
            .collect();
        let mut words = Vec::new();
        for (state, word) in [
            (TaskState::Blocked, "blocked"),
            (TaskState::Failed, "failed"),
            (TaskState::Claimed, "working"),
            (TaskState::Ready, "queued"),
            (TaskState::Done, "done"),
        ] {
            let count = states.iter().filter(|s| **s == state).count();
            if count == 0 {
                continue;
            }
            if !words.is_empty() {
                words.push((" · ".to_owned(), appearance::color(&self.theme.secondary)));
            }
            let text = if states.len() == 1 {
                word.to_owned()
            } else {
                format!("{count} {word}")
            };
            words.push((text, state_color(&self.theme, state)));
        }
        words
    }
}
