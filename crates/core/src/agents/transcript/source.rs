//! Which conversation file belongs to a terminal: only the provider
//! session id that the newest hook report of that terminal carries
//! (plain ASCII letters, digits, `-`, `_`), never recency. Shared by the
//! GUI Transcript window and the daemon's phone chat reader.
use super::Agent;
use crate::agents::conversations::valid_id;

/// The agent and verified conversation id of `session`. `Ok(None)` when
/// no hook reported an id (yet); `Err` names an agent without a
/// transcript file.
pub fn source(state: &crate::State, session: &str) -> Result<Option<(Agent, String)>, String> {
    let Some(agent) = state
        .agents
        .iter()
        .filter(|agent| agent.session_id == session && agent.parent_invocation_id.is_none())
        .max_by_key(|agent| agent.updated)
    else {
        return Ok(None);
    };
    let Some(kind) = Agent::from_kind(&agent.kind) else {
        return Err(crate::agents::display_name(&agent.kind).to_owned());
    };
    Ok(agent
        .provider_session_id
        .as_deref()
        .filter(|id| valid_id(id))
        .map(|id| (kind, id.to_owned())))
}
