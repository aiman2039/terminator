//! What the terminal streams read from the daemon: sessions, sizes and
//! snapshots. Short locks only; a snapshot is copied under the runtime
//! lock with the tap registration and rendered after it.
use std::sync::{Arc, Mutex};
use terminator_core::{AgentState, Lifecycle, SessionKind, State};
use terminator_relay_proto::app::Response;
use terminator_relay_proto::session::MAX_PLAINTEXT;
use terminator_relay_proto::term::{HostsInfo, ProjectInfo, SessionInfo, size_owner};

use super::tap::Tap;
use crate::server::{Runtime, Shared, relock};

/// Display limits so a crowded `hosts_info` always fits one relay frame.
pub(crate) const MAX_PROJECTS: usize = 64;
pub(crate) const MAX_SESSIONS: usize = 128;
const MAX_PROJECT_NAME: usize = 120;
const MAX_SESSION_LABEL: usize = 160;
const MAX_AGENT: usize = 32;
const MAX_AGENT_STATE: usize = 32;
const MAX_CONTROLLER: usize = 64;
const MAX_SCOPE: usize = 16;

/// True for characters that must not reach phone labels: controls, BiDi
/// overrides and other format characters, and Unicode separators except
/// the ordinary space.
fn removed_display_char(c: char) -> bool {
    c.is_control()
        || (c.is_whitespace() && c != ' ')
        || matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

/// Display text with dangerous characters removed and a character limit.
pub(crate) fn clean_text(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|c| !removed_display_char(*c))
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Sanitizes and caps the rows of one `hosts_info` answer.
pub(crate) fn sanitize_hosts(info: &mut HostsInfo) {
    info.scope = clean_text(&info.scope, MAX_SCOPE);
    if info.projects.len() > MAX_PROJECTS {
        info.projects.truncate(MAX_PROJECTS);
    }
    if info.sessions.len() > MAX_SESSIONS {
        info.sessions.truncate(MAX_SESSIONS);
    }
    for project in &mut info.projects {
        project.name = clean_text(&project.name, MAX_PROJECT_NAME);
    }
    for session in &mut info.sessions {
        session.label = clean_text(&session.label, MAX_SESSION_LABEL);
        session.agent = session
            .agent
            .as_deref()
            .map(|agent| clean_text(agent, MAX_AGENT));
        session.agent_state = session
            .agent_state
            .as_deref()
            .map(|state| clean_text(state, MAX_AGENT_STATE));
        session.controller = session
            .controller
            .as_deref()
            .map(|name| clean_text(name, MAX_CONTROLLER));
    }
}

fn encoded_len(id: u64, info: &HostsInfo) -> Option<usize> {
    let mut response = Response::ok(id);
    response.hosts = Some(Box::new(info.clone()));
    serde_json::to_vec(&response).ok().map(|bytes| bytes.len())
}

fn trim_rows<T>(rows: &mut Vec<T>) -> bool {
    if rows.is_empty() {
        return false;
    }
    let keep = rows.len().saturating_mul(3) / 4;
    rows.truncate(keep);
    true
}

/// Builds a sanitized `hosts_info` response that fits one relay frame.
/// Rows are dropped from the end of sessions, then projects, until the
/// encoded response is within [`MAX_PLAINTEXT`].
pub(crate) fn hosts_response(id: u64, mut info: HostsInfo) -> Response {
    sanitize_hosts(&mut info);
    while encoded_len(id, &info).is_none_or(|len| len > MAX_PLAINTEXT) {
        if trim_rows(&mut info.sessions) {
            continue;
        }
        if trim_rows(&mut info.projects) {
            continue;
        }
        break;
    }
    let mut response = Response::ok(id);
    response.hosts = Some(Box::new(info));
    response
}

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
/// hook report carries a Claude Code or Codex conversation id. Review
/// sessions are never chat targets.
pub(super) fn has_chat(state: &State, session: &str) -> bool {
    let local = state
        .sessions
        .iter()
        .any(|s| s.id == session && s.remote.is_none() && !s.review);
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
    let mut info = HostsInfo {
        projects,
        sessions,
        scope: scope.to_owned(),
    };
    sanitize_hosts(&mut info);
    info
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

#[cfg(test)]
mod tests {
    use super::*;

    fn project(index: usize, name: String) -> ProjectInfo {
        ProjectInfo {
            id: format!("p{index}"),
            name,
            remote: false,
            missing: false,
        }
    }

    fn session(index: usize, label: String) -> SessionInfo {
        SessionInfo {
            id: format!("s{index}"),
            project: "p0".into(),
            label,
            kind: "shell".into(),
            agent: None,
            agent_state: None,
            live: true,
            rows: 24,
            cols: 80,
            desktop_attached: false,
            chat: false,
            controller: Some("bad\u{202E}name\n".into()),
        }
    }

    #[test]
    fn hosts_info_caps_rows_lengths_and_strips_unsafe_characters() {
        let dirty = format!(
            " bad\n\u{202E}\u{200B}\u{2028}name{}",
            "x".repeat(MAX_PROJECT_NAME + 100)
        );
        let mut info = HostsInfo {
            projects: (0..MAX_PROJECTS * 3)
                .map(|index| project(index, dirty.clone()))
                .collect(),
            sessions: (0..MAX_SESSIONS * 3)
                .map(|index| session(index, dirty.clone()))
                .collect(),
            scope: "control\n".into(),
        };
        let response = hosts_response(7, info.clone());
        let hosts = response.hosts.unwrap();
        assert!(hosts.projects.len() <= MAX_PROJECTS);
        assert!(hosts.sessions.len() <= MAX_SESSIONS);
        assert_eq!(hosts.scope, "control");
        for project in &hosts.projects {
            assert!(project.name.chars().count() <= MAX_PROJECT_NAME);
            assert!(!project.name.chars().any(removed_display_char));
        }
        for session in &hosts.sessions {
            assert!(session.label.chars().count() <= MAX_SESSION_LABEL);
            assert!(!session.label.chars().any(removed_display_char));
            assert!(
                session
                    .controller
                    .as_deref()
                    .is_none_or(|name| !name.chars().any(removed_display_char))
            );
        }
        assert!(encoded_len(7, &hosts).unwrap() <= MAX_PLAINTEXT);
        // The input itself is sanitized in place too.
        sanitize_hosts(&mut info);
        assert_eq!(info.projects.len(), MAX_PROJECTS);
        assert_eq!(info.sessions.len(), MAX_SESSIONS);
        assert!(!info.projects[0].name.chars().any(removed_display_char));
    }

    #[test]
    fn oversized_hosts_answers_drop_rows_until_one_frame_fits() {
        let long = "é".repeat(MAX_SESSION_LABEL);
        let info = HostsInfo {
            projects: (0..MAX_PROJECTS)
                .map(|index| project(index, "P".repeat(MAX_PROJECT_NAME)))
                .collect(),
            sessions: (0..MAX_SESSIONS)
                .map(|index| session(index, long.clone()))
                .collect(),
            scope: "control".into(),
        };
        let response = hosts_response(99, info);
        let bytes = serde_json::to_vec(&response).unwrap();
        assert!(bytes.len() <= MAX_PLAINTEXT, "{} bytes", bytes.len());
        let hosts = response.hosts.unwrap();
        assert!(hosts.sessions.len() < MAX_SESSIONS || hosts.projects.len() < MAX_PROJECTS);
    }
}
