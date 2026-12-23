//! One task on a remote agent: its prompt, its turn, and its result on the
//! board.
use super::{
    super::remote_turn::{Call, Event, Link},
    remote::Board,
};
use anyhow::{Result, ensure};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use terminator_core::{
    atomic_write,
    flow::{Job, job::JOBS},
    remote::agent::{CallError, Report, UNKNOWN_TURN, clean_text},
    swarm::{
        BlockInput, BlockKind, SettleInput, Task, TaskState, db,
        placement::{self, RemoteRun},
        prompts::{self, Verdict},
        tasks, transitions,
    },
};

/// Without contact, before the board says so.
const TELL_LOST: Duration = Duration::from_secs(30);
/// Without contact, before the task goes to the owner.
const GIVE_UP: Duration = Duration::from_hours(3);
/// Characters of a remote reply on the board. The file has all of it.
const NOTE: usize = 4096;
/// Bytes of the task's messages, and of the results it needs, in a prompt.
const CONTEXT: usize = 24 * 1024;

pub(super) struct Work {
    pub(super) key: String,
    pub(super) run: RemoteRun,
    call: Call,
    lost: Option<Instant>,
    told_lost: bool,
    /// The turn ended; the board does not have the result yet.
    pub(super) outcome: Option<Outcome>,
}

pub(super) struct Outcome {
    end: End,
    note: String,
    /// The whole reply, when the note has only a part.
    reply: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Done,
    Failed,
    /// The agent asks something. The lead can answer.
    Blocked,
    /// Nobody knows what the agent did. Only the owner continues.
    Held,
}

impl Outcome {
    pub(super) fn new(end: End, text: &str) -> Self {
        let (note, cut) = clean_text(text, NOTE);
        Self {
            end,
            note: if note.is_empty() {
                "The agent gave no text.".into()
            } else {
                note
            },
            reply: cut.then(|| text.to_owned()),
        }
    }

    fn held(worker: &str, reason: &str) -> Self {
        Self::new(
            End::Held,
            &format!(
                "The result on {worker} cannot be read: {reason}\nThe agent may have changed files there. Check that computer first. When you unblock this task, it runs again on this computer."
            ),
        )
    }
}

impl Work {
    pub(super) fn new(key: String, run: RemoteRun, call: Call) -> Self {
        Self {
            key,
            run,
            call,
            lost: None,
            told_lost: false,
            outcome: None,
        }
    }

    /// Reads the turn. Returns true when this agent cannot work any more.
    pub(super) fn look(&mut self, link: &dyn Link, board: &Board<'_>) -> bool {
        if self.outcome.is_some() {
            return false;
        }
        let name = self.run.worker.name.clone();
        let mut gone = false;
        self.outcome = match self.call.poll(link, &mut self.run.turn) {
            Event::Waiting => return false,
            Event::Running => {
                if std::mem::take(&mut self.told_lost) {
                    board.event(Some(&self.key), &format!("{name} answers again"));
                }
                self.lost = None;
                None
            }
            Event::Unknown => self.no_contact(board, &name),
            Event::Done(report) => {
                self.read_files(&report);
                let (verdict, text) = prompts::split_reply(&report.result);
                let end = match verdict {
                    Verdict::Done => End::Done,
                    Verdict::Blocked => End::Blocked,
                    Verdict::Failed => End::Failed,
                };
                Some(Outcome::new(end, text))
            }
            Event::Failed(report) if report.error.starts_with(UNKNOWN_TURN) => {
                Some(Outcome::held(&name, "the host does not know this turn."))
            }
            Event::Failed(report) => {
                self.read_files(&report);
                Some(Outcome::new(End::Failed, &report.error))
            }
            // The host refused the prompt, so no agent has this task.
            Event::Refused {
                reason,
                prompt: true,
            } => Some(Outcome::new(End::Failed, &format!("{name}: {reason}"))),
            Event::Refused { reason, .. } => Some(Outcome::held(&name, &reason)),
            Event::Ended => {
                gone = true;
                Some(Outcome::held(&name, &CallError::Ended.to_string()))
            }
            Event::Wrong(problem) => {
                gone = true;
                Some(Outcome::held(&name, problem))
            }
        };
        if let Ok(conn) = db::open_db(board.dir) {
            let _ = placement::save_run(&conn, &self.key, &self.run);
        }
        gone
    }

    fn no_contact(&mut self, board: &Board<'_>, name: &str) -> Option<Outcome> {
        let since = self.lost.get_or_insert_with(Instant::now).elapsed();
        if since >= GIVE_UP {
            return Some(Outcome::held(name, "no contact for 3 hours."));
        }
        if since >= TELL_LOST && !std::mem::replace(&mut self.told_lost, true) {
            board.event(
                Some(&self.key),
                &format!(
                    "No contact with {name}. \"{}\" stays with its agent, which may still work",
                    self.key
                ),
            );
        }
        None
    }

    fn read_files(&mut self, report: &Report) {
        let commit = report.current_head.as_str();
        if (7..=64).contains(&commit.len()) && commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            commit.clone_into(&mut self.run.commit);
        }
        self.run.dirty = report.dirty;
    }

    /// Writes the outcome to the board. Every part can run again after an
    /// error or a stop.
    pub(super) fn settle(&mut self, board: &Board<'_>) -> Result<()> {
        let Some(outcome) = &self.outcome else {
            return Ok(());
        };
        let mut note = outcome.note.clone();
        if let Some(reply) = &outcome.reply {
            let path = save_reply(board.dir, &self.run.turn.id, reply)?;
            note.push_str(&format!("\n… Full reply: {}", path.display()));
            self.run.turn.result = Some(path);
        }
        let mut conn = db::open_db(board.dir)?;
        let task = tasks::get_task(&conn, &self.key)?;
        if task.role != "reviewer" {
            note.push_str(&format!("\n\n{}", files(&self.run)));
        }
        placement::save_run(&conn, &self.key, &self.run)?;
        let actor = self.run.actor.as_str();
        // The owner can settle a task while its agent still works.
        if task.state == TaskState::Claimed && task.claimed_by.as_deref() == Some(actor) {
            let block = BlockInput {
                task_key: &self.key,
                actor,
                reason: &note,
                kind: BlockKind::NeedsInput,
            };
            match outcome.end {
                End::Done | End::Failed => transitions::settle_task(
                    &mut conn,
                    &SettleInput {
                        task_key: &self.key,
                        done: outcome.end == End::Done,
                        actor,
                        note: Some(&note),
                    },
                )?,
                End::Blocked => transitions::block_task(&mut conn, &block)?,
                End::Held => transitions::hold_task(&mut conn, &block)?,
            };
        }
        self.run.finished = true;
        placement::save_run(&conn, &self.key, &self.run)?;
        Ok(())
    }
}

/// Where the user finds the files. Nothing fetches, merges or pushes them.
fn files(run: &RemoteRun) -> String {
    let target = &run.worker.target;
    let commit = if run.commit.is_empty() {
        "commit not known".to_owned()
    } else {
        format!("commit {:.12}", run.commit)
    };
    format!(
        "Files on {}: folder {}, branch {}, {commit}{}",
        run.worker.name,
        clean_text(&target.folder, 1024).0,
        target.branch(),
        if run.dirty == Some(true) {
            ", and changes that are not in a commit"
        } else {
            ""
        }
    )
}

fn save_reply(dir: &Path, turn: &str, text: &str) -> Result<PathBuf> {
    let jobs = dir.join(JOBS);
    std::fs::create_dir_all(&jobs)?;
    ensure!(jobs.symlink_metadata()?.is_dir(), "Invalid jobs directory");
    let path = Job::file(dir, turn, "md");
    atomic_write(&path, text.as_bytes())?;
    Ok(path)
}

/// The newest `items` that fit in [`CONTEXT`], in their order.
fn newest(items: Vec<String>) -> String {
    let mut left = CONTEXT;
    let mut kept: Vec<String> = Vec::new();
    for item in items.into_iter().rev() {
        if item.len() > left {
            kept.push("(Older text is not shown.)".into());
            break;
        }
        left = left.saturating_sub(item.len());
        kept.push(item);
    }
    kept.reverse();
    kept.join("\n\n")
}

/// The whole prompt of `task` for a remote agent.
pub(super) fn prompt(board: &Board<'_>, task: &Task, actor: &str) -> Result<String> {
    let conn = db::open_db(board.dir)?;
    let places = placement::read_all(&conn)?;
    let (mut needs, mut texts) = (Vec::new(), Vec::new());
    let mut seen = BTreeSet::new();
    let mut open = task.needs.clone();
    while let Some(key) = open.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        let need = tasks::get_task(&conn, &key)?;
        let note = clean_text(need.result_note.as_deref().unwrap_or_default(), 1000).0;
        if let Some(run) = places.get(&key).and_then(|place| place.run.clone()) {
            needs.push((key, run, note));
        } else {
            // A decision has an answer and no files.
            texts.push(format!("[result of {key}] {note}"));
            open.extend(need.needs);
        }
    }
    texts.extend(
        transitions::read_thread(&conn, &task.key)?
            .into_iter()
            .filter(|message| message.author != "system")
            .map(|message| format!("[{}] {}", message.author, message.body)),
    );
    let mut left = CONTEXT;
    let branches: Vec<String> = needs
        .iter()
        .map(|(_, run, _)| run.worker.target.branch())
        .collect();
    let needs: Vec<prompts::RemoteNeed<'_>> = needs
        .iter()
        .zip(&branches)
        .map(|((key, run, note), branch)| {
            let fits = note.len() <= left;
            left = left.saturating_sub(note.len());
            prompts::RemoteNeed {
                key,
                folder: &run.worker.target.folder,
                branch,
                commit: &run.commit,
                note: if fits { note } else { "" },
            }
        })
        .collect();
    Ok(prompts::remote_prompt(
        task.role == "reviewer",
        &prompts::PromptTask {
            board_id: &board.config.id,
            task_key: &task.key,
            actor,
            brief: &task.brief,
        },
        &needs,
        &newest(texts),
    ))
}
