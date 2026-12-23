//! Read-only project review for the iPhone (`remote-review-v1`).
//!
//! Access is enforced by the terminal hub: the computer switch and a device
//! scope of View or higher. Local projects run read-only Git; SSH projects
//! have a clean boundary here and answer `unsupported` until a remote
//! backend is wired.
mod chips;
mod filters;
mod fit;
mod history;
mod revision;
mod run;
mod sanitize;
mod status;
mod tree;
pub(crate) mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use terminator_core::remote_relay::{Options, Scope};
use terminator_relay_proto::app::{PhoneOp, Response, error_code};
use terminator_relay_proto::keys;
use terminator_relay_proto::review::Payload;
use terminator_relay_proto::term::{Mode, OpenAuth, error_code as term_code};

use crate::server::{Shared, relock};

/// Longest total time for one review operation (wall clock).
pub(crate) const OVERALL_MS: u64 = run::OVERALL_MS;

enum Project {
    Local { name: String, path: PathBuf },
    Remote,
}

/// True for every review operation.
pub(crate) fn is_review(op: &PhoneOp) -> bool {
    matches!(
        op,
        PhoneOp::ReviewSummary { .. }
            | PhoneOp::ReviewChanges { .. }
            | PhoneOp::ReviewDiff { .. }
            | PhoneOp::ReviewTree { .. }
            | PhoneOp::ReviewSearch { .. }
            | PhoneOp::ReviewPreview { .. }
            | PhoneOp::ReviewHistory { .. }
            | PhoneOp::ReviewBlame { .. }
            | PhoneOp::ReviewCommit { .. }
    )
}

/// Handles one review operation; `None` for any other operation.
pub(crate) fn handle(
    shared: &Arc<Shared>,
    id: u64,
    op: &PhoneOp,
    deadline_ms: u64,
) -> Option<Response> {
    if !is_review(op) {
        return None;
    }
    Some(execute(shared, id, op, deadline_ms))
}

/// Project id of a review operation, for owner routing and tests.
pub(crate) fn project_id(op: &PhoneOp) -> Option<&str> {
    project_id_of(op)
}

/// Current computer options and device access for review. The caller must
/// check this before queue admission and again before a worker executes.
pub(crate) fn access(shared: &Shared, device: &str) -> Result<Options, &'static str> {
    let effective = terminator_core::policy::EffectivePolicy::load();
    if effective.error.is_some()
        || effective.policy.disable_terminal
        || effective.policy.relay.disabled
    {
        return Err(term_code::FORBIDDEN);
    }
    let options = relock(&shared.state).settings.remote_relay.clone();
    if !options.enabled || !options.terminal {
        return Err(term_code::FORBIDDEN);
    }
    access_scope(shared, device)?;
    Ok(options)
}

/// Checks only the shared device scope. A cross-generation job was already
/// checked against the active generation's switch before dispatch.
pub(crate) fn access_scope(shared: &Shared, device: &str) -> Result<(), &'static str> {
    shared.remote_relay.refresh_store();
    let store = relock(&shared.remote_relay.store);
    match store.find(device) {
        Some(found) if found.scope >= Scope::View => Ok(()),
        Some(_) => Err(term_code::FORBIDDEN),
        None => Err(error_code::NOT_FOUND),
    }
}

/// Records one refused review request in relay-audit.log.
pub(crate) fn record_refusal(shared: &Shared, device: &str, code: &str) {
    relock(&shared.remote_relay.audit)
        .refuse(crate::relay::audit::entry(device, "refused", "", code));
}

/// What one protected review read needs to verify.
pub(crate) struct AuthCheck<'a> {
    pub device: &'a str,
    pub room: &'a str,
    pub h: &'a [u8],
    pub op: &'a PhoneOp,
}

fn auth_fields(op: &PhoneOp) -> Option<(&str, &str, u64)> {
    match op {
        PhoneOp::ReviewDiff {
            project,
            auth,
            open_ctr,
            ..
        }
        | PhoneOp::ReviewTree {
            project,
            auth,
            open_ctr,
            ..
        }
        | PhoneOp::ReviewPreview {
            project,
            auth,
            open_ctr,
            ..
        }
        | PhoneOp::ReviewHistory {
            project,
            auth,
            open_ctr,
            ..
        }
        | PhoneOp::ReviewBlame {
            project,
            auth,
            open_ctr,
            ..
        }
        | PhoneOp::ReviewCommit {
            project,
            auth,
            open_ctr,
            ..
        } => Some((project, auth, *open_ctr)),
        _ => None,
    }
}

/// Verifies the fresh device-key signature of one protected review read.
/// Returns the counter to remember, or `None` for an unprotected operation.
pub(crate) fn check_auth(
    shared: &Shared,
    request: &AuthCheck<'_>,
    last: Option<u64>,
) -> Result<Option<u64>, &'static str> {
    let Some((project, auth, open_ctr)) = auth_fields(request.op) else {
        return Ok(None);
    };
    if auth.is_empty() {
        return Err(term_code::AUTH);
    }
    let key = relock(&shared.remote_relay.store)
        .find(request.device)
        .and_then(|device| keys::unb64(&device.public_key).ok());
    let open = OpenAuth {
        kind: "review",
        session: project,
        mode: Mode::View,
        open_ctr,
    };
    let signed = key.is_some_and(|key| {
        open.verify(&key, (request.room, request.h), auth).is_ok()
            && keys::device_id(&key).is_ok_and(|id| id == request.device)
    });
    if !signed || last.is_some_and(|last| open_ctr <= last) {
        return Err(term_code::AUTH);
    }
    Ok(Some(open_ctr))
}

fn project_of(shared: &Shared, id: &str) -> Option<Project> {
    let state = relock(&shared.state);
    if let Some(project) = state.projects.iter().find(|project| project.id == id) {
        return Some(Project::Local {
            name: project.name.clone(),
            path: project.path.clone(),
        });
    }
    state
        .remote_projects
        .iter()
        .find(|project| project.id == id)
        .map(|_| Project::Remote)
}

fn execute(shared: &Arc<Shared>, id: u64, op: &PhoneOp, deadline_ms: u64) -> Response {
    let project_id = project_id_of(op).unwrap_or_default();
    let project = match project_of(shared, project_id) {
        Some(project) => project,
        None => {
            return Response::failed(id, error_code::NOT_FOUND, "Project not found.");
        }
    };
    let (name, path) = match project {
        Project::Remote => {
            return Response::failed(
                id,
                error_code::UNSUPPORTED,
                "Review is not available for SSH projects yet.",
            );
        }
        Project::Local { name, path } => (name, path),
    };
    if !path.is_dir() {
        return Response::failed(id, error_code::NOT_FOUND, "Project folder not found.");
    }
    let deadline_ms = if deadline_ms == 0 {
        crate::relay::now_ms().saturating_add(OVERALL_MS)
    } else {
        deadline_ms
    };
    if crate::relay::now_ms() >= deadline_ms {
        return Response::failed(id, error_code::FAILED, "Review timed out.");
    }
    let repo = match run::Repo::open(&path, deadline_ms) {
        Ok(repo) => repo,
        Err(error) => return Response::failed(id, error_code::FAILED, clean(&error.to_string())),
    };
    let pr_metadata = relock(&shared.state).settings.pr_metadata;
    match run_op(&repo, &name, op, pr_metadata) {
        Ok(payload) => fit::response(id, payload),
        Err(error) => Response::failed(id, error_code::FAILED, clean(&error.to_string())),
    }
}

fn project_id_of(op: &PhoneOp) -> Option<&str> {
    match op {
        PhoneOp::ReviewSummary { project }
        | PhoneOp::ReviewChanges { project, .. }
        | PhoneOp::ReviewDiff { project, .. }
        | PhoneOp::ReviewTree { project, .. }
        | PhoneOp::ReviewSearch { project, .. }
        | PhoneOp::ReviewPreview { project, .. }
        | PhoneOp::ReviewHistory { project, .. }
        | PhoneOp::ReviewBlame { project, .. }
        | PhoneOp::ReviewCommit { project, .. } => Some(project),
        _ => None,
    }
}

fn run_op(
    repo: &run::Repo,
    name: &str,
    op: &PhoneOp,
    pr_metadata: bool,
) -> anyhow::Result<Payload> {
    match op {
        PhoneOp::ReviewSummary { project } => status::summary(repo, project, name, pr_metadata),
        PhoneOp::ReviewChanges { scope, .. } => status::changes(repo, *scope),
        PhoneOp::ReviewDiff { path, scope, .. } => status::diff(repo, *scope, path),
        PhoneOp::ReviewTree { path, .. } => tree::tree(repo, path),
        PhoneOp::ReviewSearch { query, .. } => tree::search(repo, query),
        PhoneOp::ReviewPreview { path, rev, .. } => tree::preview(repo, path, rev),
        PhoneOp::ReviewHistory { path, .. } => history::history(repo, path),
        PhoneOp::ReviewBlame { path, .. } => history::blame(repo, path),
        PhoneOp::ReviewCommit { hash, .. } => history::commit(repo, hash),
        _ => anyhow::bail!("Not a review operation"),
    }
}

fn clean(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Review failed");
    line.chars().filter(|c| !c.is_control()).take(200).collect()
}
