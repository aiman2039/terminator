//! Board writes from the Swarm tab (quick task, comment, decision), action
//! queue polling with draft restore on error, and background board re-read.
use super::*;

/// Draft text preserved so a failed SQLite write never drops user input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DraftRestore {
    QuickTask(QuickTaskDraft),
    Reply { key: String, text: String },
}

/// Completion payload for one background swarm mutation.
pub(super) struct ActionResult {
    pub(super) outcome: Result<Option<String>, String>,
    pub(super) restore: Option<DraftRestore>,
}

/// Summary of drained background action completions from one poll tick.
#[derive(Default)]
pub(super) struct ActionPoll {
    pub(super) infos: Vec<String>,
    pub(super) errors: Vec<String>,
    pub(super) succeeded: bool,
}

impl SwarmState {
    pub(super) fn push_action(&mut self, rx: Receiver<ActionResult>) {
        self.actions.push(rx);
    }

    pub(super) fn has_pending_actions(&self) -> bool {
        !self.actions.is_empty()
    }

    /// Drains finished or disconnected action receivers while keeping in-flight ones.
    pub(super) fn poll_actions(&mut self) -> ActionPoll {
        let mut poll = ActionPoll::default();
        let mut restores = Vec::new();
        self.actions.retain(|rx| match rx.try_recv() {
            Ok(res) => {
                apply_action_result(res, &mut poll, &mut restores);
                false
            }
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => true,
        });
        for restore in restores {
            self.restore_draft(restore);
        }
        poll
    }

    fn restore_draft(&mut self, restore: DraftRestore) {
        match restore {
            DraftRestore::QuickTask(saved) => {
                if self.quick_task.key.trim().is_empty() && self.quick_task.brief.trim().is_empty()
                {
                    self.quick_task = saved;
                }
            }
            DraftRestore::Reply { key, text } => {
                let entry = self.reply_drafts.entry(key).or_default();
                if entry.trim().is_empty() {
                    *entry = text;
                }
            }
        }
    }
}

fn apply_action_result(res: ActionResult, poll: &mut ActionPoll, restores: &mut Vec<DraftRestore>) {
    match res.outcome {
        Ok(note) => {
            poll.succeeded = true;
            if let Some(msg) = note {
                poll.infos.push(msg);
            }
        }
        Err(err) => {
            poll.errors.push(err);
            if let Some(restore) = res.restore {
                restores.push(restore);
            }
        }
    }
}

impl App {
    /// Returns failed tasks to Ready.
    pub(super) fn reopen_tasks(&mut self, dir: PathBuf, keys: Vec<String>) {
        self.run_swarm_job(move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            for key in &keys {
                transitions::unblock_or_reopen(
                    &mut conn,
                    &UnblockInput {
                        task_key: key,
                        actor: "owner",
                        answer: Some("Reopened by owner"),
                        mark_done: false,
                    },
                )
                .map_err(|e| e.to_string())?;
            }
            let mut note = match keys.as_slice() {
                [key] => format!("Task {key} returned to Ready."),
                keys => format!("{} tasks returned to Ready.", keys.len()),
            };
            if !events::runner_alive(&dir) {
                note.push_str(" Resume the swarm to run it.");
            }
            Ok(Some(note))
        });
    }

    pub(super) fn submit_quick_task(&mut self, dir: PathBuf) {
        let draft = &mut self.swarm.quick_task;
        let key = draft.key.trim().to_owned();
        let brief = draft.brief.trim().to_owned();
        let role = if draft.role.trim().is_empty() {
            "worker".to_owned()
        } else {
            draft.role.trim().to_owned()
        };
        let needs: Vec<String> = draft
            .needs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if key.is_empty() || brief.is_empty() {
            self.error.set("Task key and brief are required.");
            return;
        }
        let saved = QuickTaskDraft {
            open: true,
            ..draft.clone()
        };
        draft.key.clear();
        draft.brief.clear();
        draft.needs.clear();
        let input = CreateTask {
            key: key.clone(),
            channel: CHANNEL_WORK.to_owned(),
            role,
            brief,
            labels: BTreeMap::new(),
            needs,
            created_by: "owner".to_owned(),
        };
        self.run_swarm_job_with_restore(Some(DraftRestore::QuickTask(saved)), move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            tasks::create_task(&mut conn, &input).map_err(|e| e.to_string())?;
            Ok(Some(format!("Created task {key}.")))
        });
    }

    pub(super) fn submit_comment(&mut self, dir: PathBuf, key: String, unblock: bool) {
        let raw = self.swarm.reply_drafts.remove(&key).unwrap_or_default();
        let text = raw.trim().to_owned();
        if text.is_empty() && !unblock {
            return;
        }
        let restore = (!raw.trim().is_empty()).then(|| DraftRestore::Reply {
            key: key.clone(),
            text: raw,
        });
        self.run_swarm_job_with_restore(restore, move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            if unblock {
                let answer = (!text.is_empty()).then_some(text.as_str());
                transitions::unblock_or_reopen(
                    &mut conn,
                    &UnblockInput {
                        task_key: &key,
                        actor: "owner",
                        answer,
                        mark_done: false,
                    },
                )
                .map_err(|e| e.to_string())?;
                Ok(Some(format!("Unblocked task {key}.")))
            } else {
                transitions::post_message(&mut conn, &key, "owner", &text)
                    .map_err(|e| e.to_string())?;
                Ok(None)
            }
        });
    }

    /// Stops the running worker and holds the task in Blocked as paused.
    /// The runner stops the worker on its next poll; Resume returns it to Ready.
    pub(super) fn pause_task(&mut self, dir: PathBuf, key: String) {
        self.run_swarm_job(move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            transitions::pause_task(&mut conn, &key, "owner", "Paused by owner")
                .map_err(|e| e.to_string())?;
            Ok(Some(format!(
                "Paused {key}. Resume it when you want it to run again."
            )))
        });
    }

    /// Sends one line to the running terminal worker and records it in the thread.
    /// It presses Enter only on this explicit click.
    pub(super) fn submit_instruct(&mut self, dir: PathBuf, key: String, session: String) {
        let raw = self.swarm.reply_drafts.remove(&key).unwrap_or_default();
        let text = terminator_core::one_line(&raw);
        if text.is_empty() {
            self.swarm.reply_drafts.insert(key, raw);
            self.error.set("Write an instruction first.");
            return;
        }
        let restore = Some(DraftRestore::Reply {
            key: key.clone(),
            text: raw,
        });
        let paths = self.paths.clone();
        self.run_swarm_job_with_restore(restore, move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            let task = tasks::get_task(&conn, &key).map_err(|e| e.to_string())?;
            if task.state != terminator_core::swarm::TaskState::Claimed {
                return Err(format!(
                    "Task {key} is {}, not claimed; nothing was sent.",
                    task.state.as_str()
                ));
            }
            if task.session_id.as_deref() != Some(session.as_str()) {
                return Err(format!(
                    "The running session for {key} changed. Refresh the board and try again."
                ));
            }
            transitions::post_message(&mut conn, &key, "owner", &text)
                .map_err(|e| e.to_string())?;
            drop(conn);
            terminator_core::send_session_text(&paths, &session, &text, true).map_err(|e| {
                format!("Saved to the thread, but could not send the instruction: {e}")
            })?;
            Ok(Some(format!(
                "Instruction sent to the running agent for {key}."
            )))
        });
    }

    pub(super) fn submit_decision(&mut self, dir: PathBuf, key: String) {
        let raw = self.swarm.reply_drafts.remove(&key).unwrap_or_default();
        let answer = raw.trim().to_owned();
        if answer.is_empty() {
            self.error
                .set("Enter an answer before approving the decision.");
            return;
        }
        let restore = DraftRestore::Reply {
            key: key.clone(),
            text: raw,
        };
        self.run_swarm_job_with_restore(Some(restore), move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            transitions::unblock_or_reopen(
                &mut conn,
                &UnblockInput {
                    task_key: &key,
                    actor: "owner",
                    answer: Some(&answer),
                    mark_done: true,
                },
            )
            .map_err(|e| e.to_string())?;
            Ok(Some(format!("Answered decision {key}.")))
        });
    }
}

/// Re-reads a board in full only when its event cursor moved past `known`.
pub(super) fn read_board(dir: &std::path::Path, known: Option<i64>) -> Option<Refreshed> {
    let conn = db::open_db(dir).ok()?;
    let cursor = events::latest_cursor(&conn).ok()?;
    if known == Some(cursor) {
        let config = db::read_config(&conn).ok()?;
        let status = events::runner_status(dir, config.ended);
        return Some(Refreshed::Same {
            config: Box::new(config),
            status,
        });
    }
    drop(conn);
    events::snapshot(dir)
        .ok()
        .map(|s| Refreshed::Changed(Box::new(s)))
}

/// Applies a refresh, in its order, onto the boards from the last one.
pub(super) fn merge_refresh(old: Vec<BoardSnapshot>, fresh: Vec<Refreshed>) -> Vec<BoardSnapshot> {
    let mut old: HashMap<String, BoardSnapshot> =
        old.into_iter().map(|b| (b.config.id.clone(), b)).collect();
    fresh
        .into_iter()
        .filter_map(|item| match item {
            Refreshed::Changed(snap) => Some(*snap),
            Refreshed::Same { config, status } => {
                let mut snap = old.remove(&config.id)?;
                snap.config = *config;
                snap.status = status;
                Some(snap)
            }
        })
        .collect()
}
