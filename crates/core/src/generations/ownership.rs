use super::{GenerationsError, Result};
use crate::{Paths, Request, fs};
use fs2::FileExt;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

use super::catalog::{Catalog, Generation, Status, exists};
use super::owner_index::owner_index;

pub(super) fn process_alive(pid: u32) -> bool {
    crate::signals::process_alive(pid)
}

pub(super) fn owner_is_serving(root: &Paths, owner: &Generation) -> Result<bool> {
    Ok(
        Catalog::open(root)?.active()?.as_deref() == Some(owner.id.as_str())
            && crate::transport::probe_ipc(&owner.paths().socket()),
    )
}

/// `None` means the owner is still live. A missing runtime is death: a reused PID
/// must not keep that generation's sessions attached.
pub(super) fn claim_dead_owner(owner: &Generation, pid: u32) -> Result<Option<std::fs::File>> {
    let path = owner.runtime.join("daemon.lock");
    match fs::OpenOptions::new().write(true).open(&path) {
        Ok(lock) => {
            if lock.try_lock_exclusive().is_err() || process_alive(pid) {
                return Ok(None);
            }
            Ok(Some(lock))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if owner.status == Status::Prepared || owner_socket_open(owner) {
                return Ok(None);
            }
            fs::create_dir_all(&owner.runtime)?;
            let mut options = fs::OpenOptions::new();
            options.create(true).truncate(false).write(true);
            #[cfg(unix)]
            options.mode(0o600);
            let lock = options.open(&path)?;
            if lock.try_lock_exclusive().is_err() {
                return Ok(None);
            }
            Ok(Some(lock))
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) fn owner_socket_open(owner: &Generation) -> bool {
    crate::transport::probe_ipc(&owner.paths().socket())
}

pub fn owner_for(paths: &Paths, request: &Request) -> Result<Paths> {
    if !exists(paths) {
        return Ok(paths.clone());
    }
    let catalog = Catalog::open(paths)?;
    let owners = catalog.generations()?;
    let (session, vnc_session) = request_sessions(request);
    if let Some(paths) = find_session_owner(FindSessionOwnerInput {
        owners: &owners,
        request,
        session,
        vnc_session,
    })? {
        return Ok(paths);
    }
    if session.is_some()
        || vnc_session.is_some()
        || matches!(
            request,
            Request::Notice { .. } | Request::DismissTerminalNotice { .. }
        )
    {
        return Err(GenerationsError::OwnerUnavailable {
            request: request.name(),
        });
    }
    if let Request::CloseIdleSessions { generation, .. } = request {
        return owners
            .into_iter()
            .find(|g| &g.id == generation)
            .map(|g| g.paths())
            .ok_or_else(|| GenerationsError::UnknownCloseOwner {
                generation: generation.clone(),
            });
    }
    let active = catalog
        .active()?
        .ok_or(GenerationsError::NoActiveGeneration)?;
    owners
        .into_iter()
        .find(|g| g.id == active)
        .map(|g| g.paths())
        .ok_or(GenerationsError::ActiveUnregistered { generation: active })
}

fn request_sessions(request: &Request) -> (Option<&str>, Option<&str>) {
    let session = match request {
        Request::Stop { session }
        | Request::Rename { session, .. }
        | Request::Remove { session }
        | Request::RemoteAgent { session, .. }
        | Request::Cwd { session, .. }
        | Request::Attach { session, .. }
        | Request::History { session }
        | Request::EditorCompare { session }
        | Request::EditorSave { session }
        | Request::EditorStatus { session }
        | Request::Screen { session }
        | Request::CommandBlocks { session, .. }
        | Request::TerminalNotify { session, .. }
        | Request::QuotaNotify { session, .. }
        | Request::ShellCommand { session }
        | Request::ShellPrompt { session, .. }
        | Request::SetSessionParent { session, .. }
        | Request::ClearHistory {
            session: Some(session),
        } => Some(session.as_str()),
        Request::Focus { session } if !session.is_empty() => Some(session.as_str()),
        Request::Hook(e) | Request::HookUsage(e) => Some(e.terminal_session_id.as_str()),
        _ => None,
    };
    let vnc_session = match request {
        Request::VncDisconnect { session }
        | Request::VncInput { session, .. }
        | Request::VncFrame { session, .. }
        | Request::VncTransfer { session, .. }
        | Request::VncTransferStatus { session, .. } => Some(session.as_str()),
        _ => None,
    };
    (session, vnc_session)
}

struct FindSessionOwnerInput<'a> {
    owners: &'a [Generation],
    request: &'a Request,
    session: Option<&'a str>,
    vnc_session: Option<&'a str>,
}

fn find_session_owner(input: FindSessionOwnerInput<'_>) -> Result<Option<Paths>> {
    let FindSessionOwnerInput {
        owners,
        request,
        session,
        vnc_session,
    } = input;
    if session.is_none()
        && vnc_session.is_none()
        && !matches!(
            request,
            Request::Notice { .. } | Request::DismissTerminalNotice { .. }
        )
    {
        return Ok(None);
    }
    // One unreadable store (pruned mid-scan, missing, corrupt) must not
    // stop routing to the owners that are readable; report it only when
    // no readable owner has the target.
    let mut unreadable = None;
    for owner in owners {
        if owner.status == Status::Prepared {
            continue;
        }
        let index = match owner_index(&owner.paths()) {
            Ok(index) => index,
            Err(error) => {
                unreadable.get_or_insert((owner.id.clone(), error));
                continue;
            }
        };
        let matches = match request {
            Request::Notice { id, .. } => index.notifications.contains(id),
            Request::DismissTerminalNotice { id } => index.terminal_notices.contains(id),
            Request::VncDisconnect { .. }
            | Request::VncInput { .. }
            | Request::VncFrame { .. }
            | Request::VncTransfer { .. }
            | Request::VncTransferStatus { .. } => {
                vnc_session.is_some_and(|id| index.vnc_sessions.contains(id))
            }
            _ => session.is_some_and(|id| index.sessions.contains(id)),
        };
        if matches {
            return Ok(Some(owner.paths()));
        }
    }
    if let Some((generation, error)) = unreadable {
        return Err(GenerationsError::UnreadableStore {
            generation,
            source: Box::new(error),
        });
    }
    Ok(None)
}

pub fn validate_endpoint(root: &Paths, paths: &Paths, generation: &str) -> Result<()> {
    let owner = Catalog::open(root)?
        .generations()?
        .into_iter()
        .find(|g| g.id == generation)
        .ok_or_else(|| GenerationsError::Unregistered {
            generation: generation.to_owned(),
        })?;
    if owner.data.canonicalize()? != paths.data.canonicalize()?
        || owner.runtime.canonicalize()? != paths.runtime.canonicalize()?
    {
        return Err(GenerationsError::RoutingMismatch {
            generation: generation.to_owned(),
        });
    }
    Ok(())
}
