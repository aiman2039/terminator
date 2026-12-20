//! Board task and message conversion for the phone wire: bounded text, a
//! one-line `activity`, and parsed decision hints.
use terminator_core::swarm::decision::parse_decision;
use terminator_core::swarm::{CHANNEL_DECISIONS, Task, TaskMessage, TaskState};
use terminator_relay_proto::app::{DaemonMessage, Response};
use terminator_relay_proto::session::MAX_PLAINTEXT;
use terminator_relay_proto::swarm::{MAX_ACTIVITY, SwarmMessage, SwarmTask};
use terminator_relay_proto::text::one_line;

/// Author of runner notes (assignments, expired leases); never shown as activity.
const SYSTEM_AUTHOR: &str = "system";
const MAX_HINT: usize = 160;

/// Largest task `updated_at`, or 0 for an empty board.
pub(super) fn revision(tasks: &[Task]) -> u64 {
    tasks.iter().map(|t| t.updated_at).max().unwrap_or(0)
}

/// Converts one task; `thread` (oldest first) supplies `activity` when given.
pub(super) fn to_wire_task(task: Task, thread: Option<&[TaskMessage]>) -> SwarmTask {
    let activity = thread.and_then(|msgs| activity(&task, msgs));
    let (recommendation, options) = decision_hints(&task);
    SwarmTask {
        key: task.key,
        channel: task.channel,
        role: task.role,
        brief: truncate(&task.brief, 1024),
        state: task.state.as_str().to_owned(),
        needs: task.needs,
        claimed_by: task.claimed_by,
        lease_until: task.lease_until,
        block_kind: task.block_kind.map(|k| k.as_str().to_owned()),
        block_reason: task.block_reason.map(|r| truncate(&r, 512)),
        result_note: task.result_note.map(|n| truncate(&n, 512)),
        worktree_name: task.worktree_name,
        session_id: task.session_id,
        created_by: task.created_by,
        updated_at: task.updated_at,
        activity,
        recommendation,
        options,
    }
}

/// The latest message not written by the runner and not the creation brief.
fn activity(task: &Task, thread: &[TaskMessage]) -> Option<String> {
    thread
        .iter()
        .rev()
        .filter(|m| m.author != SYSTEM_AUTHOR)
        .filter(|m| !(m.author == task.created_by && m.body == task.brief))
        .find_map(|m| visible_line(&m.body, MAX_ACTIVITY))
}

/// Recommendation and options of a blocked task. A decision also reads its
/// brief (where `escalate` stores the recommendation); a work task reads only
/// its block reason, since its brief is the work itself.
fn decision_hints(task: &Task) -> (Option<String>, Vec<String>) {
    if task.state != TaskState::Blocked {
        return (None, Vec::new());
    }
    let reason = task.block_reason.as_deref().unwrap_or_default();
    let hints = if task.channel == CHANNEL_DECISIONS {
        parse_decision(&[reason, &task.brief])
    } else {
        parse_decision(&[reason])
    };
    let recommendation = hints
        .recommendation
        .and_then(|r| visible_line(&r, MAX_HINT));
    let options = hints
        .options
        .iter()
        .filter_map(|o| visible_line(o, MAX_HINT))
        .collect();
    (recommendation, options)
}

/// One visible line of at most `max` chars (an ellipsis marks a cut).
fn visible_line(text: &str, max: usize) -> Option<String> {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (mut line, cut) = one_line(&collapsed, max.saturating_sub(1));
    if cut {
        line.push('…');
    }
    (!line.is_empty()).then_some(line)
}

pub(super) fn to_wire_message(msg: TaskMessage) -> SwarmMessage {
    SwarmMessage {
        id: msg.id,
        author: msg.author,
        body: truncate(&msg.body, 2048),
        created_at: msg.created_at,
    }
}

pub(super) fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

/// Encoded size of `resp` as sent to the phone.
fn encoded_len(resp: &Response) -> usize {
    DaemonMessage::Response(resp.clone())
        .encode()
        .map_or(usize::MAX, |bytes| bytes.len())
}

/// Drops tasks from the end of a snapshot or changes reply until it fits
/// one relay frame ([`MAX_PLAINTEXT`]); a larger reply would be dropped.
/// Returns whether any task was left out.
pub(super) fn fit_tasks(resp: &mut Response) -> bool {
    let mut cut = false;
    loop {
        let len = encoded_len(resp);
        if len <= MAX_PLAINTEXT {
            return cut;
        }
        let tasks = match (
            resp.swarm_board.as_deref_mut(),
            resp.swarm_changes.as_deref_mut(),
        ) {
            (Some(board), _) => &mut board.tasks,
            (None, Some(changes)) => &mut changes.tasks,
            (None, None) => return cut,
        };
        if tasks.is_empty() {
            return cut;
        }
        // Keep a share proportional to the budget, at least one task fewer.
        let keep = tasks
            .len()
            .saturating_mul(MAX_PLAINTEXT)
            .checked_div(len)
            .unwrap_or(0);
        tasks.truncate(keep.min(tasks.len().saturating_sub(1)));
        cut = true;
    }
}

/// Drops the oldest thread messages until the reply fits one relay frame.
pub(super) fn fit_messages(resp: &mut Response) {
    while encoded_len(resp) > MAX_PLAINTEXT {
        let Some(thread) = resp.swarm_thread.as_deref_mut() else {
            return;
        };
        if thread.messages.is_empty() {
            return;
        }
        let drop = (thread.messages.len() / 4).max(1);
        thread.messages.drain(..drop);
    }
}
