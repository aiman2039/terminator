use super::*;

pub fn write_frame<T: Serialize>(writer: &mut impl Write, value: &T) -> Result<(), FrameError> {
    let data = serde_json::to_vec(value)?;
    let too_large = || FrameError::TooLarge { bytes: data.len() };
    if data.len() > MAX_FRAME {
        return Err(too_large());
    }
    let len = u32::try_from(data.len()).map_err(|_| too_large())?;
    writer.write_all(&len.to_be_bytes())?;
    writer.write_all(&data)?;
    writer.flush()?;
    Ok(())
}
pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> Result<T, FrameError> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let n = u32::from_be_bytes(header) as usize;
    if n > MAX_FRAME {
        return Err(FrameError::TooLarge { bytes: n });
    }
    let mut bytes = vec![0; n];
    reader.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn connect(
    paths: &Paths,
    request: Request,
    token: Option<String>,
) -> Result<transport::Stream> {
    connect_hint(ConnectHintInput {
        paths,
        request,
        token,
        snapshot_hint: None,
    })
}
struct ConnectHintInput<'a> {
    paths: &'a Paths,
    request: Request,
    token: Option<String>,
    snapshot_hint: Option<SnapshotHint>,
}

fn connect_hint(input: ConnectHintInput<'_>) -> Result<transport::Stream> {
    let ConnectHintInput {
        paths,
        request,
        token,
        snapshot_hint,
    } = input;
    let routed = generations::owner_for(paths, &request)?;
    let paths = &routed;
    let mut s = transport::Stream::connect_ipc(&paths.socket())?;
    s.set_timeouts(request.response_deadline(), Duration::from_secs(3))?;
    write_frame(
        &mut s,
        &Envelope {
            version: PROTOCOL_VERSION,
            auth: match token {
                Some(t) => t,
                None => paths.token()?,
            },
            snapshot_chunks: matches!(request, Request::Snapshot | Request::VncFrame { .. }),
            ssh_errors: true,
            request,
            snapshot_hint,
        },
    )?;
    Ok(s)
}
pub fn rpc(paths: &Paths, request: Request) -> Result<Response> {
    if matches!(request, Request::Snapshot) && generations::exists(paths) {
        return Ok(Response::State(Box::new(generations::snapshot(paths)?)));
    }
    let broadcast = matches!(
        &request,
        Request::Heartbeat { .. } | Request::ClearHistory { session: None }
    ) || matches!(&request, Request::Focus { session } if session.is_empty());
    if generations::exists(paths) && broadcast {
        fanout_owners(paths, &request)?;
        return Ok(Response::Ok);
    }
    if generations::exists(paths)
        && let Some(owner) = archived_generation(paths, &request)?
        && !matches!(
            request,
            Request::Archived { .. }
                | Request::Shutdown
                | Request::ShutdownIfIdle
                | Request::Snapshot
        )
    {
        return rpc(
            paths,
            Request::Archived {
                generation: owner,
                request: Box::new(request),
            },
        );
    }
    for _ in 0..3 {
        let mut stream = connect(paths, request.clone(), None)?;
        let response = snapshot::read_response(&mut stream)?;
        if let Response::Redirect { generation } = &response
            && generations::exists(paths)
            && redirect_allowed(&request)
        {
            if !generations::Catalog::open(paths)?
                .generations()?
                .iter()
                .any(|g| &g.id == generation)
            {
                return Err(IpcError::UnregisteredRedirect {
                    generation: generation.clone(),
                });
            }
            continue;
        }
        return response.checked();
    }
    Err(IpcError::Unstable {
        request: request.name(),
    })
}

pub(crate) fn redirect_allowed(request: &Request) -> bool {
    matches!(
        request,
        Request::Create { .. }
            | Request::CreateRemoteAgent(_)
            | Request::CreateRestored { .. }
            | Request::CreateReview { .. }
            | Request::AddProject { .. }
            | Request::AddRemoteProject { .. }
            | Request::RemoveRemoteProject { .. }
            | Request::SetRemoteProjectGroup { .. }
            | Request::UpdateRemoteProject { .. }
            | Request::SetRemoteProjectForwards { .. }
            | Request::SaveLayout { .. }
            | Request::SelectProject { .. }
            | Request::SetInitCommand { .. }
            | Request::Settings(_)
            | Request::RelaySettings(_)
            | Request::WorktreeAdd { .. }
            | Request::SshWorktreeAdd(_)
            | Request::WorktreeRemove { .. }
            | Request::VncProfileSave { .. }
            | Request::VncProfileRemove { .. }
            | Request::VncForgetCredential { .. }
            | Request::VncConnect { .. }
    )
}

fn fanout_owners(paths: &Paths, request: &Request) -> Result<()> {
    let catalog = generations::Catalog::open(paths)?;
    let active = catalog.active()?;
    for owner in catalog.generations()? {
        if owner.status == generations::Status::Prepared {
            continue;
        }
        if generations::historical(&owner, active.as_deref()) {
            if matches!(request, Request::ClearHistory { .. }) {
                rpc(
                    paths,
                    Request::Archived {
                        generation: owner.id,
                        request: Box::new(request.clone()),
                    },
                )?;
            }
        } else {
            let result = rpc(&owner.paths(), request.clone());
            // Old owners may outlive their temporary runtime files. Their
            // health is reported by Snapshot; a best-effort focus heartbeat
            // must still reach the active owner and other healthy owners.
            // Explicit history mutations continue to report every failure.
            let best_effort = matches!(request, Request::Heartbeat { .. })
                || matches!(&request, Request::Focus { session } if session.is_empty());
            if !best_effort || active.as_deref() == Some(owner.id.as_str()) {
                result?;
            }
        }
    }
    Ok(())
}

fn archived_generation(paths: &Paths, request: &Request) -> Result<Option<String>> {
    let catalog = generations::Catalog::open(paths)?;
    let active = catalog.active()?;
    let target = generations::owner_for(paths, request)?;
    archived_owner(&catalog, active.as_deref(), &target)
}

/// The retired generation whose data directory is `target`, if any.
pub(crate) fn archived_owner(
    catalog: &generations::Catalog,
    active: Option<&str>,
    target: &Paths,
) -> Result<Option<String>> {
    Ok(catalog
        .generations()?
        .into_iter()
        .find(|g| g.data == target.data && generations::historical(g, active))
        .map(|g| g.id))
}

/// Sends one line of user text into a live terminal session, then optionally
/// presses Enter as a separate write. Text and Enter in one write look like a
/// paste with a line break to agent input boxes, not a submit. This shares
/// the input path of `terminator-hook ctl send`.
pub fn send_session_text(
    paths: &Paths,
    session: &str,
    text: &str,
    enter: bool,
) -> Result<(), IpcError> {
    if text.len() > 1024 * 1024 {
        return Err(IpcError::InvalidInput {
            message: "Input exceeds 1 MiB".to_owned(),
        });
    }
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return Err(IpcError::InvalidInput {
            message: "Text must not contain line breaks or control characters".to_owned(),
        });
    }
    if enter {
        type_and_enter_session(paths, session, text.as_bytes())
    } else {
        attach_and_input(paths, session, text.as_bytes())
    }
}

/// Types `bytes` into a live terminal session without pressing Enter.
pub fn attach_and_input(paths: &Paths, session: &str, bytes: &[u8]) -> Result<(), IpcError> {
    send_attach_input(paths, session, bytes)
}

/// Types `bytes`, then presses Enter in a second write. The gap grows with
/// text length so a busy agent input box processes all of it first.
pub fn type_and_enter_session(paths: &Paths, session: &str, bytes: &[u8]) -> Result<(), IpcError> {
    if !bytes.is_empty() {
        send_attach_input(paths, session, bytes)?;
        std::thread::sleep(type_gap(bytes));
    }
    send_attach_input(paths, session, b"\r")
}

fn type_gap(bytes: &[u8]) -> Duration {
    let extra = u64::try_from(bytes.len() / 64)
        .unwrap_or(u64::MAX)
        .saturating_mul(10)
        .min(700);
    Duration::from_millis(300).saturating_add(Duration::from_millis(extra))
}

fn session_geometry(paths: &Paths, session: &str) -> Result<(u16, u16), IpcError> {
    let state = match rpc(paths, Request::Snapshot)? {
        Response::State(state) => state,
        _ => {
            return Err(IpcError::InvalidInput {
                message: "Expected daemon snapshot".to_owned(),
            });
        }
    };
    let record = state
        .sessions
        .iter()
        .find(|s| s.id == session)
        .ok_or_else(|| IpcError::InvalidInput {
            message: "Unknown session ID".to_owned(),
        })?;
    if !record.lifecycle.live() {
        return Err(IpcError::InvalidInput {
            message: "Session ended".to_owned(),
        });
    }
    Ok((record.rows.max(1), record.cols.max(1)))
}

fn send_attach_input(paths: &Paths, session: &str, bytes: &[u8]) -> Result<(), IpcError> {
    use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
    let (rows, cols) = session_geometry(paths, session)?;
    let mut stream = connect(
        paths,
        Request::Attach {
            session: session.to_owned(),
            rows,
            cols,
        },
        None,
    )?;
    stream.set_timeouts(Duration::from_secs(5), Duration::from_secs(5))?;
    read_frame::<Response>(&mut stream)?.checked()?;
    write_frame(
        &mut stream,
        &Request::Input {
            data: B64.encode(bytes),
        },
    )?;
    stream.flush().map_err(FrameError::Io)?;
    // Read what the daemon streams back before closing. A close that leaves
    // unread output in the socket can reset the connection and discard the
    // input frame the daemon has not read yet. Keep draining until a fixed
    // deadline, even while a busy agent writes.
    let started = std::time::Instant::now();
    let limit = Duration::from_millis(500);
    loop {
        let elapsed = started.elapsed();
        if elapsed >= limit {
            break;
        }
        let wait = limit
            .saturating_sub(elapsed)
            .min(Duration::from_millis(100));
        stream.set_read_timeout(Some(wait))?;
        match read_frame::<Response>(&mut stream) {
            Ok(Response::End) | Err(_) => break,
            Ok(_) => {}
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotHint {
    pub generation: String,
    pub revision: u64,
    #[serde(default)]
    pub catalog_revision: u64,
    #[serde(default)]
    pub owner_revisions: Vec<(String, u64, Option<String>, generations::Status)>,
}
impl State {
    #[must_use]
    pub fn snapshot_hint(&self) -> SnapshotHint {
        SnapshotHint {
            generation: self.generation.clone(),
            revision: self.revision,
            catalog_revision: self.catalog_revision,
            owner_revisions: self
                .generations
                .iter()
                .map(|g| {
                    (
                        g.owner.id.clone(),
                        g.revision,
                        g.error.clone(),
                        g.owner.status.clone(),
                    )
                })
                .collect(),
        }
    }
}
pub fn conditional_snapshot(paths: &Paths, hint: Option<SnapshotHint>) -> Result<Response> {
    if generations::exists(paths) {
        let state = generations::snapshot(paths)?;
        return if hint.as_ref() == Some(&state.snapshot_hint()) {
            Ok(Response::Unchanged)
        } else {
            Ok(Response::State(Box::new(state)))
        };
    }
    let mut stream = connect_hint(ConnectHintInput {
        paths,
        request: Request::Snapshot,
        token: None,
        snapshot_hint: hint,
    })?;
    snapshot::read_response(&mut stream)?.checked()
}

/// Docking libraries use infinite rectangles before their first layout pass. JSON
/// encodes those as null; replace only coordinate placeholders, never optional IDs.
#[must_use]
pub fn sanitize_layout(mut value: serde_json::Value) -> serde_json::Value {
    fn walk(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    if (key == "x" || key == "y") && value.is_null() {
                        *value = serde_json::json!(0.0);
                    } else {
                        walk(value);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item);
                }
            }
            _ => {}
        }
    }
    walk(&mut value);
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::at(dir.path().join("data"));
        (dir, paths)
    }

    #[test]
    fn send_session_text_rejects_control_characters_before_ipc() {
        let (_dir, paths) = temp_paths();
        for text in ["a\nb", "a\rb", "a\x1bb", "a\x03b"] {
            let error = send_session_text(&paths, "s", text, true).unwrap_err();
            assert!(error.to_string().contains("control characters"), "{error}");
        }
    }

    #[test]
    fn send_session_text_rejects_oversize_text_before_ipc() {
        let (_dir, paths) = temp_paths();
        let text = "a".repeat(1024 * 1024 + 1);
        let error = send_session_text(&paths, "s", &text, false).unwrap_err();
        assert!(error.to_string().contains("1 MiB"), "{error}");
    }

    #[test]
    fn type_gap_grows_with_text_and_stays_bounded() {
        assert_eq!(type_gap(b""), Duration::from_millis(300));
        assert!(type_gap(&[b'a'; 640]) > Duration::from_millis(300));
        assert!(type_gap(&[b'a'; 100_000]) <= Duration::from_millis(1000));
    }
}
