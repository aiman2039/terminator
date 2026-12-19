//! What the terminal streams read from the daemon: sessions, sizes and
//! snapshots. Short locks only; a snapshot is copied under the runtime
//! lock with the tap registration and rendered after it.
use std::sync::{Arc, Mutex};
use terminator_core::{AgentState, Lifecycle, SessionKind, State};
use terminator_relay_proto::term::{HostsInfo, ProjectInfo, SessionInfo, size_owner};

use super::tap::Tap;
use crate::server::{Runtime, Shared, relock};

/// The live size of a session and who holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub rows: u16,
    pub cols: u16,
    /// A desktop pane is attached.
    pub desktop: bool,
}

/// A live runtime of a session, or `None`.
pub(super) fn live_runtime(shared: &Shared, session: &str) -> Option<Arc<Mutex<Runtime>>> {
    let runtime = shared.runtime(session).ok()?;
    let ended = {
        let rt = relock(&runtime);
        rt.ended || rt.closing
    };
    (!ended).then_some(runtime)
}

pub(super) fn size_of(runtime: &Mutex<Runtime>) -> Size {
    let rt = relock(runtime);
    let (rows, cols) = rt.parser.screen().size();
    Size {
        rows,
        cols,
        // A closed pane is removed on the next output; until then it
        // still counts as attached, which only keeps the phone from
        // resizing.
        desktop: !rt.subscribers.is_empty(),
    }
}

/// Registers `tap` (when `register`), drops what it holds and copies the
/// screen in one runtime lock, then renders the snapshot outside it.
pub(super) fn snapshot(runtime: &Mutex<Runtime>, tap: &Arc<Tap>, register: bool) -> Vec<u8> {
    let source = {
        let mut rt = relock(runtime);
        if register {
            rt.taps.push(Arc::downgrade(tap));
        }
        tap.clear();
        crate::terminal_events::snapshot_source(&rt.parser)
    };
    source.render()
}

/// The newest agent of a session that has not stopped.
fn live_agent<'a>(state: &'a State, session: &str) -> Option<&'a terminator_core::Agent> {
    state
        .agents
        .iter()
        .filter(|a| {
            a.session_id == session
                && a.parent_invocation_id.is_none()
                && a.state != AgentState::Stopped
        })
        .max_by_key(|a| a.updated)
}

/// The wire name of a state (`waiting_input`).
pub(super) fn state_name(state: AgentState) -> String {
    serde_json::to_value(state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The newest root (not subagent) agent of a session.
pub(crate) fn root_agent<'a>(
    state: &'a State,
    session: &str,
) -> Option<&'a terminator_core::Agent> {
    state
        .agents
        .iter()
        .filter(|a| a.session_id == session && a.parent_invocation_id.is_none())
        .max_by_key(|a| a.updated)
}

/// The newest hook-reported agent state of a session.
pub(crate) fn agent_state(state: &State, session: &str) -> Option<AgentState> {
    root_agent(state, session).map(|a| a.state)
}

/// Whether a chat can open for `session`: a local session whose newest
/// hook report carries a Claude Code or Codex conversation id.
pub(super) fn has_chat(state: &State, session: &str) -> bool {
    let local = state
        .sessions
        .iter()
        .any(|s| s.id == session && s.remote.is_none());
    local
        && matches!(
            terminator_core::agents::transcript::source(state, session),
            Ok(Some(_))
        )
}

/// `hosts_info`: projects and live sessions. No VNC.
pub(super) fn hosts_info(
    shared: &Shared,
    scope: &str,
    controllers: &[(String, String)],
) -> HostsInfo {
    let (mut projects, local_paths, mut sessions) = {
        let state = relock(&shared.state);
        let projects: Vec<ProjectInfo> = state
            .projects
            .iter()
            .map(|p| ProjectInfo {
                id: p.id.clone(),
                name: p.name.clone(),
                remote: false,
                missing: false,
            })
            .chain(state.remote_projects.iter().map(|p| ProjectInfo {
                id: p.id.clone(),
                name: p.name.clone(),
                remote: true,
                missing: false,
            }))
            .collect();
        let local_paths: Vec<std::path::PathBuf> =
            state.projects.iter().map(|p| p.path.clone()).collect();
        let sessions: Vec<SessionInfo> = state
            .sessions
            .iter()
            .filter(|s| s.lifecycle == Lifecycle::Running && !s.review)
            .map(|s| session_info(&state, s))
            .collect();
        (projects, local_paths, sessions)
    };
    for (info, path) in projects.iter_mut().zip(local_paths) {
        info.missing = !path.is_dir();
    }
    for info in &mut sessions {
        match live_runtime(shared, &info.id) {
            Some(runtime) => {
                let size = size_of(&runtime);
                (info.rows, info.cols, info.desktop_attached) =
                    (size.rows, size.cols, size.desktop);
            }
            None => info.live = false,
        }
        info.controller = controllers
            .iter()
            .find(|(session, _)| *session == info.id)
            .map(|(_, name)| name.clone());
    }
    HostsInfo {
        projects,
        sessions,
        scope: scope.to_owned(),
    }
}

fn session_info(state: &State, s: &terminator_core::Session) -> SessionInfo {
    let agent = live_agent(state, &s.id);
    let kind = match (&s.kind, agent) {
        (SessionKind::Editor, _) => "editor",
        (SessionKind::Shell, Some(_)) => "agent",
        (SessionKind::Shell, None) => "shell",
    };
    SessionInfo {
        id: s.id.clone(),
        project: s.project_id.clone(),
        label: state
            .terminal_titles
            .get(&s.id)
            .cloned()
            .unwrap_or_else(|| s.label.clone()),
        kind: kind.to_owned(),
        agent: agent.map(|a| a.kind.clone()),
        agent_state: agent.map(|a| state_name(a.state)),
        live: true,
        rows: s.rows,
        cols: s.cols,
        desktop_attached: false,
        chat: has_chat(state, &s.id),
        controller: None,
    }
}

/// Who holds the size of a session the phone sees. A phone that reflowed
/// the terminal owns the size even while a desktop pane is attached.
pub(super) fn owner(size: Size, phone_sized: bool) -> &'static str {
    if phone_sized {
        size_owner::PHONE
    } else if size.desktop {
        size_owner::DESKTOP
    } else {
        size_owner::NONE
    }
}
