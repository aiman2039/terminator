//! What the phone page may see and do, read from daemon state. This is an
//! allowlist: notices, a screen peek, a typed reply, dismiss and snooze.
use serde::Serialize;
use terminator_core::{AgentState, State};

/// Notice text kept on the page when the user opted in.
const TEXT_LIMIT: usize = 500;

/// One row of the phone page.
#[derive(Debug, Serialize)]
pub(crate) struct NoticeView {
    pub id: String,
    pub agent: String,
    pub state: AgentState,
    pub label: &'static str,
    pub session: String,
    pub project: String,
    /// Used by the relay only; never serialized on the loopback phone page.
    #[serde(skip_serializing)]
    pub project_id: String,
    /// Used by the relay only, like `project_id`; `session` is the label.
    #[serde(skip_serializing)]
    pub session_id: String,
    pub created: u64,
    pub snoozed: bool,
    /// A reply can be typed: the agent waits for input, not permission.
    pub replyable: bool,
    /// Only with Settings → Phone page → Notice text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Why a notice action was refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    NotFound,
    /// The notice was dismissed or resolved, or the agent moved on.
    Stale,
}

/// Agent notices that are not dismissed or resolved, newest first.
pub(crate) fn notices(state: &State, include_text: bool, now: u64) -> Vec<NoticeView> {
    let mut rows: Vec<NoticeView> = state
        .notifications
        .iter()
        .filter(|n| !n.dismissed && !n.resolved)
        .filter_map(|n| {
            let session = state.sessions.iter().find(|s| s.id == n.session_id)?;
            let project = state
                .projects
                .iter()
                .find(|p| p.id == session.project_id)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let agent = state
                .agents
                .iter()
                .find(|a| a.invocation_id == n.invocation_id)
                .map_or_else(|| "agent".to_owned(), |a| a.kind.clone());
            Some(NoticeView {
                id: n.id.clone(),
                agent,
                state: n.state,
                label: n.state.label(),
                session: session.label.clone(),
                project,
                project_id: session.project_id.clone(),
                session_id: session.id.clone(),
                created: n.created,
                snoozed: n.snoozed_until > now,
                replyable: reply_session(state, &n.id, n.state).is_ok(),
                text: include_text.then(|| clean_text(&n.summary)),
            })
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.created));
    rows
}

/// The live session of a listed notice, for Peek.
pub(crate) fn peek_session(state: &State, id: &str) -> Result<String, Refusal> {
    let notice = state
        .notifications
        .iter()
        .find(|n| n.id == id && !n.dismissed && !n.resolved)
        .ok_or(Refusal::NotFound)?;
    live_session(state, &notice.session_id)
}

/// The session a reply to notice `id` goes to. The phone sends the state
/// it showed (`seen`); the reply is refused unless the notice is still
/// open in that state and its agent waits for input. A permission notice
/// never takes a free text reply: only the permission gate may answer it.
pub(crate) fn reply_session(state: &State, id: &str, seen: AgentState) -> Result<String, Refusal> {
    let notice = state
        .notifications
        .iter()
        .find(|n| n.id == id)
        .ok_or(Refusal::NotFound)?;
    let agent_waits = state
        .agents
        .iter()
        .find(|a| a.invocation_id == notice.invocation_id)
        .is_some_and(|a| a.state == notice.state);
    if notice.dismissed
        || notice.resolved
        || notice.uncertain
        || notice.snoozed_until > terminator_core::now()
        || notice.state != AgentState::WaitingInput
        || notice.state != seen
        || !agent_waits
    {
        return Err(Refusal::Stale);
    }
    live_session(state, &notice.session_id).map_err(|_| Refusal::Stale)
}

/// The session a permission answer to notice `id` goes to. The notice must
/// be open in `WaitingPermission` and its agent must still wait for that.
pub(crate) fn permission_session(state: &State, id: &str) -> Result<String, Refusal> {
    let notice = state
        .notifications
        .iter()
        .find(|n| n.id == id)
        .ok_or(Refusal::NotFound)?;
    let agent_waits = state
        .agents
        .iter()
        .find(|a| a.invocation_id == notice.invocation_id)
        .is_some_and(|a| a.state == AgentState::WaitingPermission);
    if notice.dismissed
        || notice.resolved
        || notice.uncertain
        || notice.snoozed_until > terminator_core::now()
        || notice.state != AgentState::WaitingPermission
        || notice.passive
        || !agent_waits
    {
        return Err(Refusal::Stale);
    }
    live_session(state, &notice.session_id).map_err(|_| Refusal::Stale)
}

fn live_session(state: &State, session: &str) -> Result<String, Refusal> {
    state
        .sessions
        .iter()
        .find(|s| s.id == session && s.lifecycle.live())
        .map(|s| s.id.clone())
        .ok_or(Refusal::NotFound)
}

pub(crate) fn clean_text(summary: &str) -> String {
    summary
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(TEXT_LIMIT)
        .collect::<String>()
        .trim()
        .to_owned()
}
