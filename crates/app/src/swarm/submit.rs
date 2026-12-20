//! Board writes from the Swarm tab (quick task, comment, decision) and the
//! background board re-read.
use super::*;

impl App {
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
        self.run_swarm_job(move || {
            let mut conn = db::open_db(&dir).map_err(|e| e.to_string())?;
            tasks::create_task(&mut conn, &input).map_err(|e| e.to_string())?;
            Ok(Some(format!("Created task {key}.")))
        });
    }

    pub(super) fn submit_comment(&mut self, dir: PathBuf, key: String, unblock: bool) {
        let text = self.swarm.reply_draft.trim().to_owned();
        if text.is_empty() && !unblock {
            return;
        }
        self.swarm.reply_draft.clear();
        self.run_swarm_job(move || {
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

    pub(super) fn submit_decision(&mut self, dir: PathBuf, key: String) {
        let answer = self
            .swarm
            .decision_drafts
            .remove(&key)
            .unwrap_or_default()
            .trim()
            .to_owned();
        if answer.is_empty() {
            self.error
                .set("Enter an answer before approving the decision.");
            return;
        }
        self.run_swarm_job(move || {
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
