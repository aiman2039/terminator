//! Swarm pushes: one push when tasks of a running local board start to wait
//! for the user (`worker_blocked`, merged per board and scan) and one summary
//! push when a board ends (`swarm_finished`).
//!
//! Read only: the `MAX_BOARDS` most recently written boards (file mtimes,
//! no database opened to choose them) are read at most every
//! `SCAN_EVERY_MS` with a short busy timeout, only while terminal access is
//! on, and only for devices with View or Full control scope. What was seen
//! is kept in `relay-swarm-pushes.json` minus what still waits in the push
//! queue, so a restart or a later scan never repeats a sent push and an
//! unsent one is pushed again. A board that cannot be read keeps its
//! previous state. Without that file the first scan only records the boards.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;
use terminator_core::remote_relay::Scope;
use terminator_core::swarm::{TaskFilter, TaskState, db, tasks};
use terminator_relay_proto::control;
use terminator_relay_proto::push::{PushAlert, kind};

use super::notices::Pending;
use super::{Ctx, Engine};
use crate::server::relock;

pub(super) const SCAN_EVERY_MS: u64 = 10_000;
/// How long a scan waits for a busy board database before skipping it.
const SCAN_BUSY: Duration = Duration::from_millis(100);
const FILE: &str = "relay-swarm-pushes.json";
/// Newest boards read per scan.
const MAX_BOARDS: usize = 64;
/// Longest question in a push body (UTF-8 bytes); the sealed push must fit
/// `MAX_PUSH_PAYLOAD`.
pub(super) const MAX_QUESTION_BYTES: usize = 1024;
const MAX_NAME_CHARS: usize = 40;

/// What was seen of each board at the last scan.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Seen {
    #[serde(default)]
    boards: BTreeMap<String, SeenBoard>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SeenBoard {
    /// Keys of blocked tasks (read only for running boards).
    #[serde(default)]
    blocked: BTreeSet<String>,
    #[serde(default)]
    ended: bool,
}

/// The engine's swarm scan state.
#[derive(Default)]
pub(super) struct Watch {
    seen: Option<Seen>,
    /// What the state file holds.
    saved: Option<Seen>,
    at: u64,
}

/// One board as read now.
#[derive(Clone, Debug, Default)]
pub(super) struct BoardNow {
    pub id: String,
    pub name: String,
    pub running: bool,
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    /// Blocked task keys and their reason (the question).
    pub blocked: Vec<(String, String)>,
    /// The read failed: the previous seen state is kept.
    pub unread: bool,
}

/// One swarm push before it is sealed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SwarmPush {
    pub kind: &'static str,
    pub board: String,
    /// The board name as shown in titles.
    pub name: String,
    pub task: Option<String>,
    /// The blocked tasks this push is about.
    pub keys: Vec<String>,
    pub title: String,
    /// The question; sent only with the notice-text opt-in.
    pub question: Option<String>,
}

impl SwarmPush {
    pub(super) fn alert(&self, include_text: bool) -> PushAlert {
        let thread = match &self.task {
            Some(task) => format!("board:{}/task:{task}", self.board),
            None => format!("board:{}", self.board),
        };
        PushAlert {
            title: self.title.clone(),
            body: self.question.clone().filter(|_| include_text),
            kind: Some(self.kind.to_owned()),
            thread: Some(thread),
            board: Some(self.board.clone()),
            task: self.task.clone(),
            ..PushAlert::default()
        }
    }

    /// This queued push merged with a `newer` one of the same board: newly
    /// blocked tasks add up, any other push replaces it.
    pub(super) fn merged(&self, newer: &SwarmPush) -> SwarmPush {
        if self.kind != kind::WORKER_BLOCKED || newer.kind != kind::WORKER_BLOCKED {
            return newer.clone();
        }
        let mut keys = self.keys.clone();
        for key in &newer.keys {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        if keys.len() == newer.keys.len() {
            return newer.clone();
        }
        many_blocked(&newer.board, &newer.name, keys)
    }
}

impl Engine {
    /// Reads local boards and queues swarm pushes; see the module docs.
    pub(super) fn check_swarm(&mut self, ctx: &Ctx<'_>) {
        if !self.ready || !ctx.terminal {
            self.swarm_watch = Watch::default();
            return;
        }
        if self.swarm_watch.seen.is_some()
            && ctx.now_ms < self.swarm_watch.at.saturating_add(SCAN_EVERY_MS)
        {
            return;
        }
        self.swarm_watch.at = ctx.now_ms;
        let state_dir = &ctx.service.data;
        let shared = ctx.host.shared();
        let boards_data = shared
            .catalog_paths
            .as_ref()
            .map_or(&shared.paths.data, |paths| &paths.data);
        let (now, present) = read_boards(boards_data);
        let prev = self.swarm_watch.seen.take().or_else(|| {
            let loaded = load(state_dir);
            self.swarm_watch.saved.clone_from(&loaded);
            loaded
        });
        let (seen, pushes) = diff(prev.as_ref(), &now, &present);
        self.swarm_watch.seen = Some(seen);
        let devices: Vec<String> = if pushes.is_empty() {
            Vec::new()
        } else {
            let store = relock(&ctx.service.store);
            store
                .devices()
                .filter(|d| d.apns_token.is_some())
                .map(|d| d.id.clone())
                .filter(|id| store.scope(id) >= Scope::View)
                .collect()
        };
        for swarm in pushes {
            let group = format!("board:{}", swarm.board);
            self.queue(devices.clone(), &group, &Pending::Swarm(swarm));
        }
    }

    /// Saves the seen state without what a queued push has not sent yet.
    /// Runs after each push drain.
    pub(super) fn persist_swarm(&mut self, state_dir: &Path) {
        let Some(mut out) = self.swarm_watch.seen.clone() else {
            return;
        };
        for push in self.pending_swarm() {
            let Some(board) = out.boards.get_mut(&push.board) else {
                continue;
            };
            if push.kind == kind::SWARM_FINISHED {
                board.ended = false;
            }
            for key in &push.keys {
                board.blocked.remove(key);
            }
        }
        if self.swarm_watch.saved.as_ref() != Some(&out) {
            save(state_dir, &out);
            self.swarm_watch.saved = Some(out);
        }
    }
}

/// The newest local boards (blocked tasks only for running boards) and
/// the ids of every board on disk.
pub(super) fn read_boards(data: &Path) -> (Vec<BoardNow>, BTreeSet<String>) {
    let dirs = db::board_dirs_by_mtime(data);
    let id_of = |dir: &Path| {
        dir.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
    };
    let present = dirs.iter().filter_map(|dir| id_of(dir)).collect();
    let boards = dirs
        .iter()
        .take(MAX_BOARDS)
        .filter_map(|dir| {
            let id = id_of(dir)?;
            Some(read_board(dir, &id).unwrap_or(BoardNow {
                id,
                unread: true,
                ..BoardNow::default()
            }))
        })
        .collect();
    (boards, present)
}

fn read_board(dir: &Path, id: &str) -> Option<BoardNow> {
    let conn = db::open_db_waiting(dir, SCAN_BUSY).ok()?;
    let summary = db::summarize_conn(dir, &conn).ok()?;
    let running = !summary.status.ended();
    let blocked = if running && summary.blocked > 0 {
        let filter = TaskFilter {
            channel: None,
            state: Some(TaskState::Blocked),
            role: None,
            label: None,
        };
        tasks::list_tasks(&conn, &filter)
            .ok()?
            .into_iter()
            .map(|task| (task.key, task.block_reason.unwrap_or_default()))
            .collect()
    } else {
        Vec::new()
    };
    Some(BoardNow {
        total: [
            summary.claimed,
            summary.blocked,
            summary.done,
            summary.failed,
        ]
        .into_iter()
        .fold(summary.ready, usize::saturating_add),
        done: summary.done,
        failed: summary.failed,
        id: id.to_owned(),
        name: summary.name,
        running,
        blocked,
        unread: false,
    })
}

/// The new seen state and the pushes for what changed since `prev`.
/// Without `prev` nothing is pushed. Unread boards and boards on disk
/// (`present`) beyond the newest keep their previous state.
pub(super) fn diff(
    prev: Option<&Seen>,
    now: &[BoardNow],
    present: &BTreeSet<String>,
) -> (Seen, Vec<SwarmPush>) {
    let mut seen = Seen::default();
    let mut pushes = Vec::new();
    for board in now {
        let before = prev.and_then(|p| p.boards.get(&board.id));
        if board.unread {
            if let Some(before) = before {
                seen.boards.insert(board.id.clone(), before.clone());
            }
            continue;
        }
        let known = before.cloned().unwrap_or_default();
        let fresh: Vec<&(String, String)> = board
            .blocked
            .iter()
            .filter(|(key, _)| !known.blocked.contains(key))
            .collect();
        let name: String = control::clean_device_name(&board.name)
            .chars()
            .take(MAX_NAME_CHARS)
            .collect();
        if prev.is_some() && board.running && !fresh.is_empty() {
            pushes.push(blocked_push(&board.id, &name, &fresh));
        }
        let ended = !board.running;
        if before.is_some_and(|b| !b.ended) && ended && board.total > 0 {
            let finished = board.done.saturating_add(board.failed);
            let mut summary = format!("{finished} of {} done", board.total);
            if board.failed > 0 {
                summary.push_str(&format!(", {} failed", board.failed));
            }
            pushes.push(SwarmPush {
                kind: kind::SWARM_FINISHED,
                board: board.id.clone(),
                name: name.clone(),
                task: None,
                keys: Vec::new(),
                title: format!("Swarm · {name} · {summary}"),
                question: None,
            });
        }
        seen.boards.insert(
            board.id.clone(),
            SeenBoard {
                blocked: board.blocked.iter().map(|(key, _)| key.clone()).collect(),
                ended,
            },
        );
    }
    for (id, board) in prev.map(|p| &p.boards).into_iter().flatten() {
        if present.contains(id) && !seen.boards.contains_key(id) {
            seen.boards.insert(id.clone(), board.clone());
        }
    }
    (seen, pushes)
}

fn blocked_push(board: &str, name: &str, fresh: &[&(String, String)]) -> SwarmPush {
    match fresh {
        [(task, question)] => SwarmPush {
            kind: kind::WORKER_BLOCKED,
            board: board.to_owned(),
            name: name.to_owned(),
            task: Some(task.clone()),
            keys: vec![task.clone()],
            title: format!("Swarm · {name}"),
            question: Some(clean_question(question)).filter(|q| !q.is_empty()),
        },
        _ => many_blocked(
            board,
            name,
            fresh.iter().map(|(key, _)| key.clone()).collect(),
        ),
    }
}

fn many_blocked(board: &str, name: &str, keys: Vec<String>) -> SwarmPush {
    SwarmPush {
        kind: kind::WORKER_BLOCKED,
        board: board.to_owned(),
        name: name.to_owned(),
        task: None,
        title: format!("Swarm · {name} · {} tasks need you", keys.len()),
        keys,
        question: None,
    }
}

/// One line of display text: controls and line breaks become spaces,
/// invisible and BiDi format characters go, at most `MAX_QUESTION_BYTES`.
pub(super) fn clean_question(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        let c = if c.is_control() || c.is_whitespace() {
            ' '
        } else {
            c
        };
        if terminator_relay_proto::text::is_invisible(c) || (c == ' ' && out.ends_with(' ')) {
            continue;
        }
        if out.len().saturating_add(c.len_utf8()) > MAX_QUESTION_BYTES {
            break;
        }
        out.push(c);
    }
    out.trim().to_owned()
}

pub(super) fn load(dir: &Path) -> Option<Seen> {
    let bytes = std::fs::read(dir.join(FILE)).ok()?;
    // A damaged file counts as seen-nothing-yet: record, push nothing.
    serde_json::from_slice(&bytes).ok()
}

pub(super) fn save(dir: &Path, seen: &Seen) {
    if let Ok(bytes) = serde_json::to_vec(seen) {
        let _ = terminator_core::atomic_write(&dir.join(FILE), &bytes);
    }
}

#[cfg(test)]
#[path = "swarm_push_tests.rs"]
mod tests;
