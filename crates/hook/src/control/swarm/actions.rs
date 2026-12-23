//! Board operations shared by `terminator-hook swarm` CLI and MCP tools.
use super::{
    BlockArgs, ClaimArgs, CreateArgs, EscalateArgs, EventsArgs, PostArgs, RenewArgs, SettleArgs,
    TasksArgs, UnblockArgs, WaitArgs,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use terminator_core::{
    Paths,
    swarm::{
        BlockInput, BlockKind, ClaimRequest, CreateTask, EscalateInput, EventQuery, SettleInput,
        TaskFilter, TaskState, UnblockInput, db, events,
        placement::{self, Placement},
        tasks, transitions,
    },
};

const WAIT_POLL: Duration = Duration::from_millis(400);

fn default_actor(explicit: Option<String>, fallback: &str) -> String {
    explicit
        .filter(|a| !a.trim().is_empty())
        .or_else(|| {
            std::env::var("TERMINATOR_SWARM_ACTOR")
                .ok()
                .filter(|a| !a.trim().is_empty())
        })
        .unwrap_or_else(|| fallback.to_owned())
}

fn parse_label(raw: &str) -> Result<(String, String)> {
    let Some((k, v)) = raw.split_once('=') else {
        bail!("Label \"{raw}\" must use KEY=VALUE format");
    };
    let k = k.trim();
    let v = v.trim();
    if k.is_empty() || v.is_empty() {
        bail!("Label \"{raw}\" must have non-empty key and value");
    }
    Ok((k.to_owned(), v.to_owned()))
}

pub(super) fn status(paths: &Paths, board: &str) -> Result<Value> {
    let dir = db::board_dir(&paths.data, board)?;
    let snap = events::snapshot(&dir)?;
    let mut status = json!({
        "board": snap.config.id,
        "name": snap.config.name,
        "goal": snap.config.goal,
        "status": snap.status.label(),
        "max_workers": snap.config.max_workers,
        "auto_worktree": snap.config.auto_worktree,
        "cursor": snap.cursor,
        "tasks": snap.tasks,
    });
    if !snap.remote_workers.is_empty() {
        let computers: Vec<&str> = snap
            .remote_workers
            .iter()
            .map(|worker| worker.name.as_str())
            .collect();
        let places: BTreeMap<&String, Value> = snap
            .placements
            .iter()
            .map(|(key, place)| (key, place_json(place)))
            .collect();
        add(
            &mut status,
            json!({"remote_workers": computers, "places": places}),
        );
    }
    Ok(status)
}

/// Adds the fields of `more` to an object.
fn add(object: &mut Value, more: Value) {
    if let (Value::Object(object), Value::Object(more)) = (object, more) {
        object.extend(more);
    }
}

/// Where a task runs, without the IDs that prove the agent.
fn place_json(place: &Placement) -> Value {
    let mut out = json!({"waits_for_owner": place.held});
    if let Some(run) = &place.run {
        add(
            &mut out,
            json!({
                "computer": run.worker.name,
                "folder": run.worker.target.folder,
                "branch": run.worker.target.branch(),
                "commit": run.commit,
                "uncommitted_changes": run.dirty,
                "finished": run.finished,
            }),
        );
    }
    out
}

pub(super) fn tasks(paths: &Paths, args: TasksArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let conn = db::open_db(&dir)?;
    let state = args.state.as_deref().map(TaskState::parse).transpose()?;
    let label = args.label.as_deref().map(parse_label).transpose()?;
    let filter = TaskFilter {
        channel: args.channel,
        state,
        role: args.role,
        label,
    };
    let list = tasks::list_tasks(&conn, &filter)?;
    let cursor = events::latest_cursor(&conn)?;
    Ok(json!({"board": args.board, "cursor": cursor, "tasks": list}))
}

pub(super) fn create(paths: &Paths, args: CreateArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "lead");
    if let Some(file) = args.file {
        let raw = std::fs::read_to_string(&file)
            .with_context(|| format!("Read plan file {}", file.display()))?;
        let mut batch: Vec<CreateTask> =
            serde_json::from_str(&raw).context("Parse task plan JSON array")?;
        for item in &mut batch {
            if item.created_by.trim().is_empty() {
                item.created_by.clone_from(&actor);
            }
        }
        let created = tasks::create_tasks(&mut conn, &batch)?;
        return Ok(json!({"created": created.len(), "tasks": created}));
    }
    let key = args.key.context("Missing --key (or pass --file)")?;
    let brief = args.text.context("Missing --text (or pass --file)")?;
    let mut labels = BTreeMap::new();
    for raw in &args.labels {
        let (k, v) = parse_label(raw)?;
        labels.insert(k, v);
    }
    let input = CreateTask {
        key,
        channel: args.channel,
        role: args.role,
        brief,
        labels,
        needs: args.needs,
        created_by: actor,
    };
    let task = tasks::create_task(&mut conn, &input)?;
    Ok(json!({"task": task}))
}

pub(super) fn read(paths: &Paths, board: &str, task_key: &str) -> Result<Value> {
    let dir = db::board_dir(&paths.data, board)?;
    let conn = db::open_db(&dir)?;
    let task = tasks::get_task(&conn, task_key)?;
    let messages = transitions::read_thread(&conn, task_key)?;
    let cursor = events::latest_cursor(&conn)?;
    let mut out = json!({"task": task, "messages": messages, "cursor": cursor});
    let place = placement::read(&conn, task_key)?;
    if place != Placement::default() {
        add(&mut out, json!({"place": place_json(&place)}));
    }
    Ok(out)
}

pub(super) fn post(paths: &Paths, args: PostArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "worker");
    let msg = transitions::post_message(&mut conn, &args.task, &actor, &args.text)?;
    Ok(json!({"message": msg}))
}

pub(super) fn claim(paths: &Paths, args: ClaimArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "worker");
    let req = ClaimRequest {
        channel: args.channel,
        role: args.role,
        actor,
        lease_secs: args.lease,
        worktree_name: None,
        remote: None,
    };
    let claimed = tasks::claim_next(&mut conn, &req)?;
    Ok(json!({"claimed": claimed.is_some(), "task": claimed}))
}

pub(super) fn renew(paths: &Paths, args: RenewArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "worker");
    let task = tasks::renew_lease(&mut conn, &args.task, &actor, args.lease)?;
    Ok(json!({"task": task}))
}

pub(super) fn settle(paths: &Paths, args: SettleArgs, done: bool) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "worker");
    placement::check_agent(&conn, &args.task)?;
    let task = transitions::settle_task(
        &mut conn,
        &SettleInput {
            task_key: &args.task,
            done,
            actor: &actor,
            note: args.note.as_deref(),
        },
    )?;
    Ok(json!({"task": task}))
}

pub(super) fn block(paths: &Paths, args: BlockArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "worker");
    let kind = BlockKind::parse(&args.kind)?;
    placement::check_agent(&conn, &args.task)?;
    let task = transitions::block_task(
        &mut conn,
        &BlockInput {
            task_key: &args.task,
            actor: &actor,
            reason: &args.reason,
            kind,
        },
    )?;
    Ok(json!({"task": task}))
}

pub(super) fn unblock(paths: &Paths, args: UnblockArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "lead");
    placement::check_agent(&conn, &args.task)?;
    let task = transitions::unblock_or_reopen(
        &mut conn,
        &UnblockInput {
            task_key: &args.task,
            actor: &actor,
            answer: args.answer.as_deref(),
            mark_done: false,
        },
    )?;
    Ok(json!({"task": task}))
}

pub(super) fn escalate(paths: &Paths, args: EscalateArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut conn = db::open_db(&dir)?;
    let actor = default_actor(args.actor, "lead");
    let task = transitions::escalate_decision(
        &mut conn,
        &EscalateInput {
            key: &args.key,
            actor: &actor,
            question: &args.question,
            recommendation: args.recommendation.as_deref(),
        },
    )?;
    Ok(json!({"decision": task}))
}

pub(super) fn decide(paths: &Paths, board: &str, task_key: &str, answer: &str) -> Result<Value> {
    let dir = db::board_dir(&paths.data, board)?;
    let mut conn = db::open_db(&dir)?;
    let task = transitions::unblock_or_reopen(
        &mut conn,
        &UnblockInput {
            task_key,
            actor: "owner",
            answer: Some(answer),
            mark_done: true,
        },
    )?;
    Ok(json!({"decision": task}))
}

pub(super) fn reopen(
    paths: &Paths,
    board: &str,
    task_key: &str,
    note: Option<&str>,
) -> Result<Value> {
    let dir = db::board_dir(&paths.data, board)?;
    let mut conn = db::open_db(&dir)?;
    let task = transitions::unblock_or_reopen(
        &mut conn,
        &UnblockInput {
            task_key,
            actor: "owner",
            answer: note,
            mark_done: false,
        },
    )?;
    Ok(json!({"task": task}))
}

fn split_types(raw: Option<&str>) -> Vec<String> {
    raw.map(|text| {
        text.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn read_events(paths: &Paths, args: EventsArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let conn = db::open_db(&dir)?;
    let types = split_types(args.types.as_deref());
    let list = events::events_after(
        &conn,
        &EventQuery {
            cursor: args.after,
            channel: args.channel.as_deref(),
            types: &types,
            limit: 200,
        },
    )?;
    let cursor = list.last().map_or(args.after, |ev| ev.seq);
    Ok(json!({"cursor": cursor, "events": list}))
}

pub(super) fn wait(paths: &Paths, args: WaitArgs) -> Result<Value> {
    let dir = db::board_dir(&paths.data, &args.board)?;
    let mut types = split_types(args.types.as_deref());
    if types.is_empty() {
        types = vec![
            "task_completed".to_owned(),
            "task_failed".to_owned(),
            "task_blocked".to_owned(),
            "decision_answered".to_owned(),
        ];
    }
    let deadline = Instant::now().checked_add(Duration::from_secs(args.timeout));
    loop {
        let conn = db::open_db(&dir)?;
        let found = events::events_after(
            &conn,
            &EventQuery {
                cursor: args.after,
                channel: args.channel.as_deref(),
                types: &types,
                limit: 50,
            },
        )?;
        if !found.is_empty() {
            let cursor = found.last().map_or(args.after, |ev| ev.seq);
            return Ok(json!({"timed_out": false, "cursor": cursor, "events": found}));
        }
        if deadline.is_some_and(|end| Instant::now() >= end) {
            let cursor = events::latest_cursor(&conn)?;
            return Ok(json!({"timed_out": true, "cursor": cursor, "events": []}));
        }
        std::thread::sleep(WAIT_POLL);
    }
}
