use super::*;
use crate::server::HistoryJob;
use std::{io::Write, sync::atomic::AtomicBool, sync::mpsc};

pub(crate) struct Bootstrap {
    pub(crate) paths: Paths,
    pub(crate) catalog_paths: Option<Paths>,
    pub(crate) _legacy_guard: Option<fs::File>,
    pub(crate) _lock: fs::File,
}

pub(crate) fn bootstrap() -> Result<Bootstrap> {
    let mut paths = Paths::discover()?;
    if let Some(p) = std::env::var_os("TERMINATOR_RUNTIME_DIR") {
        paths.runtime = p.into();
    }
    paths.init()?;
    // A catalog generation's folder is deleted when it is pruned; dumps go
    // to the workspace root's crashes folder, which the GUI opens.
    let crash_dir = std::env::var_os("TERMINATOR_CATALOG_DATA")
        .map_or_else(|| paths.data.clone(), std::path::PathBuf::from);
    crash::install(crash::CrashInstall {
        binary: "terminator-daemon",
        version: env!("CARGO_PKG_VERSION"),
        data_dir: crash_dir,
        notify: None,
    });
    let catalog_paths = if let Some(data) = std::env::var_os("TERMINATOR_CATALOG_DATA") {
        Some(Paths {
            data: data.into(),
            runtime: std::env::var_os("TERMINATOR_CATALOG_RUNTIME")
                .context("Catalog runtime")?
                .into(),
        })
    } else {
        None
    };
    if let Some(root) = &catalog_paths {
        generations::validate_endpoint(
            root,
            &paths,
            &std::env::var("TERMINATOR_GENERATION").context("Missing generation identity")?,
        )?;
    }
    let _legacy_guard = if let Some(root) = &catalog_paths {
        let guard = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.runtime.join("daemon.lock"))?;
        FileExt::try_lock_shared(&guard).context("Legacy service has not retired")?;
        Some(guard)
    } else {
        None
    };
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(paths.runtime.join("daemon.lock"))?;
    lock.try_lock_exclusive()
        .context("Daemon already running")?;
    Ok(Bootstrap {
        paths,
        catalog_paths,
        _legacy_guard,
        _lock: lock,
    })
}

pub(crate) fn open_state(
    paths: &Paths,
    catalog_paths: &Option<Paths>,
) -> Result<(storage::Store, State)> {
    let (mut store, mut state) = storage::Store::open(paths)?;
    terminator_core::ssh::set_tuning(state.settings.ssh_tuning());
    recover_loaded(&mut state);
    drop_non_resumable(paths, &mut state);
    if let Some(root) = &catalog_paths {
        bind_generation(root, &mut store, &mut state)?;
    }
    advertise(&mut state, catalog_paths.is_some())?;
    let credential_paths = catalog_paths.as_ref().unwrap_or(paths);
    let pending = vnc_session::credentials::migrate(credential_paths, &mut state.vnc_profiles);
    ensure!(
        pending == 0,
        "{pending} legacy VNC passwords could not be migrated; unlock the OS credential store before restarting. Existing saved state was not overwritten"
    );
    if let Some(root) = &catalog_paths {
        let catalog = generations::Catalog::open(root)?;
        if catalog.active()?.as_deref() == Some(&state.generation) {
            catalog.save_workspace(&state)?;
        }
    }
    store.save(&state)?;
    Ok((store, state))
}

fn recover_loaded(state: &mut State) {
    // Store::open may report a quarantined store or reset settings via the
    // degraded flag; recover() clears runtime health, so keep that note.
    let load_note = state.degraded.clone();
    state.recover();
    if load_note.is_some() {
        state.degraded = load_note;
    }
}

/// Migrate existing stores: drop historical sessions without an agent
/// resume command so old plain shells/editors stop filling History.
fn drop_non_resumable(paths: &Paths, state: &mut State) {
    let removed = state.prune_non_resumable_ended();
    if !removed.is_empty()
        && let Ok(mut history) = storage::History::new(paths.clone())
    {
        for id in &removed {
            let _ = history.clear(Some(id), true);
        }
        let _ = history.flush();
    }
}

/// A catalog-managed daemon owns a brand-new generation directory.
fn bind_generation(root: &Paths, store: &mut storage::Store, state: &mut State) -> Result<()> {
    let owner = std::env::var("TERMINATOR_GENERATION")?;
    ensure!(
        state.sessions.is_empty(),
        "Generation directory must be new; never restart owned processes"
    );
    state.generation.clone_from(&owner);
    store.bind_owner(owner);
    generations::Catalog::open(root)?.refresh(state)?;
    Ok(())
}

/// Stamps the version, build and capabilities clients gate requests on.
fn advertise(state: &mut State, catalog: bool) -> Result<()> {
    state.daemon_version = Some(env!("CARGO_PKG_VERSION").into());
    state.capabilities = vec![
        terminator_core::idle_close::CAPABILITY.into(),
        STABLE_HELPER_CAPABILITY.into(),
        SHUTDOWN_IF_IDLE_CAPABILITY.into(),
        snapshot::CAPABILITY.into(),
        NVIM_REVIEW_CAPABILITY.into(),
        TERMINAL_NOTICES_CAPABILITY.into(),
        terminator_core::AGENT_QUOTA_CAPABILITY.into(),
        NOTIFICATION_SOUND_CAPABILITY.into(),
        terminator_core::EDITOR_SPELL_CAPABILITY.into(),
        NTFY_CAPABILITY.into(),
        DIFF_CLOSE_SETTINGS_CAPABILITY.into(),
        WORKTREES_CAPABILITY.into(),
        PROJECT_INIT_CAPABILITY.into(),
        terminator_core::session_parents::CAPABILITY.into(),
        SCREEN_CAPABILITY.into(),
        terminator_core::agent_workflow::TRIAGE_CAPABILITY.into(),
        terminator_core::agent_workflow::RESTORE_CAPABILITY.into(),
        terminator_core::agent_workflow::USAGE_CAPABILITY.into(),
        terminator_core::agent_workflow::STATUSLINE_USAGE_CAPABILITY.into(),
        terminator_core::command_blocks::CAPABILITY.into(),
        SESSION_FOR_PIDS_CAPABILITY.into(),
        METADATA_SETTINGS_CAPABILITY.into(),
        AGENT_PRESENCE_CAPABILITY.into(),
        VNC_CAPABILITY.into(),
        VNC_REGIONS_CAPABILITY.into(),
        terminator_core::remote::CAPABILITY.into(),
        terminator_core::ssh::HOST_KEYS_CAPABILITY.into(),
        terminator_core::ssh::sign_in::SIGN_IN_CAPABILITY.into(),
        terminator_core::remote::HOSTS_CAPABILITY.into(),
        terminator_core::remote::FORWARDING_CAPABILITY.into(),
        terminator_core::remote::TRANSFER_CAPABILITY.into(),
        terminator_core::remote::EDIT_CAPABILITY.into(),
        terminator_core::ssh::TUNING_CAPABILITY.into(),
        terminator_core::ssh::COMMAND_TIMEOUT_CAPABILITY.into(),
        terminator_core::remote::HOST_TIMEOUT_CAPABILITY.into(),
        terminator_core::remote::MOSH_CAPABILITY.into(),
        terminator_core::remote::agent::CAPABILITY.into(),
        terminator_core::remote::agent::SSH_CAPABILITY.into(),
        terminator_core::remote::agent::POOL_CAPABILITY.into(),
        terminator_core::remote::COMMANDS_CAPABILITY.into(),
        terminator_core::remote::worktree::CAPABILITY.into(),
        terminator_core::remote_apps::CAPABILITY.into(),
        terminator_core::chat::CAPABILITY.into(),
        vnc::FEATURES_CAPABILITY.into(),
        vnc::LABELS_CAPABILITY.into(),
        vnc::ERRORS_CAPABILITY.into(),
        vnc::START_COMMAND_CAPABILITY.into(),
        vnc::SHM_CAPABILITY.into(),
        vnc::DETACH_TIMEOUT_CAPABILITY.into(),
        terminator_core::local_history::CAPABILITY.into(),
        terminator_core::terminal_title::CAPABILITY.into(),
        terminator_core::local_history::LIMITS_CAPABILITY.into(),
        terminator_core::NTFY_SERVER_CAPABILITY.into(),
        crate::terminal_events::kitty_keys::CAPABILITY.into(),
        terminator_core::program_status::CAPABILITY.into(),
        terminator_core::local_history::TURN_CAPABILITY.into(),
        terminator_core::remote_reply::CAPABILITY.into(),
        terminator_core::remote_relay::CAPABILITY.into(),
        terminator_core::remote_relay::UPDATE_CAPABILITY.into(),
        terminator_core::remote_relay::prompt::CAPABILITY.into(),
        terminator_core::remote_relay::terminal::CAPABILITY.into(),
        terminator_core::policy::CAPABILITY.into(),
    ];
    if catalog {
        state.daemon_build = Some(generations::build_identity(
            std::env::current_exe()?
                .parent()
                .context("Missing executable directory")?,
        )?);
        state.daemon_catalog_version = Some(generations::CATALOG_VERSION);
        state.capabilities.push(generations::CAPABILITY.into());
    }
    Ok(())
}

/// Removes helpers and shared VNC framebuffers left by crashed daemons and
/// stages this one's helper.
pub(crate) fn stage_helper(paths: &Paths) -> Result<helper::Helper> {
    helper::cleanup_abandoned(&paths.data)?;
    crate::vnc_session::shm::remove_stale_files(&paths.runtime);
    helper::Helper::stage(
        &std::env::current_exe()?.with_file_name(exe_name("terminator-hook")),
        &paths.data,
    )
}

pub(crate) fn bind_listener(paths: &Paths) -> Result<transport::Listener> {
    let listener = transport::Listener::bind_ipc(&paths.socket())?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Writes a fresh client auth token and returns it.
pub(crate) fn publish_auth(paths: &Paths) -> Result<String> {
    let auth = random_token();
    atomic_write(&paths.auth(), auth.as_bytes())?;
    Ok(auth)
}

pub(crate) struct StartInput {
    pub(crate) helper: helper::Helper,
    pub(crate) catalog_paths: Option<Paths>,
    pub(crate) store: storage::Store,
    pub(crate) state: State,
    pub(crate) paths: Paths,
    pub(crate) auth: String,
}

/// The shared daemon state and the receivers its workers drain.
pub(crate) struct Started {
    pub(crate) shared: Arc<Shared>,
    pub(crate) history_rx: mpsc::Receiver<HistoryJob>,
    pub(crate) alert_rx: mpsc::Receiver<crate::workers::Alert>,
    pub(crate) local_history_rx: mpsc::Receiver<crate::workers::LocalHistoryJob>,
}

pub(crate) fn start_shared(input: StartInput) -> Started {
    let StartInput {
        helper,
        catalog_paths,
        store,
        mut state,
        paths,
        auth,
    } = input;
    let effective = terminator_core::policy::EffectivePolicy::refresh();
    effective.policy.apply_to_settings(&mut state.settings);
    if let Some(error) = &effective.error
        && state.degraded.is_none()
    {
        state.degraded = Some(format!("Managed policy failed closed: {error}"));
    }
    let (history, history_rx) = mpsc::sync_channel::<HistoryJob>(512);
    let (alerts, alert_rx) = mpsc::sync_channel::<crate::workers::Alert>(64);
    let (local_history, local_history_rx) =
        mpsc::sync_channel::<crate::workers::LocalHistoryJob>(4096);
    // The credential store entry follows the shared data directory.
    let ntfy_data = catalog_paths.as_ref().unwrap_or(&paths).data.clone();
    let (ntfy, ntfy_rx) = ntfy::channel();
    let remote_reply =
        crate::remote_reply::Service::new(&catalog_paths.as_ref().unwrap_or(&paths).data);
    let remote_relay = crate::relay::Service::new(&catalog_paths.as_ref().unwrap_or(&paths).data);
    let relay_owner = match &catalog_paths {
        None => true,
        Some(root) => generations::Catalog::open(root)
            .and_then(|catalog| catalog.active())
            .is_ok_and(|active| active.as_deref() == Some(state.generation.as_str())),
    };
    let shared = Arc::new(Shared {
        helper,
        catalog_paths,
        state: Mutex::new(state),
        store: Mutex::new(store),
        sessions: Mutex::new(HashMap::new()),
        vnc_sessions: Mutex::new(HashMap::new()),
        remote_apps: Mutex::new(HashMap::new()),
        chats: Mutex::new(HashMap::new()),
        paths,
        auth,
        focused: Mutex::new((false, Instant::now())),
        focused_session: Mutex::new(None),
        worktree_operations: Mutex::new(()),
        terminal_operations: Mutex::new(()),
        shutdown: AtomicBool::new(false),
        persist_pending: AtomicBool::new(false),
        relay_owner: AtomicBool::new(relay_owner),
        history,
        alerts,
        ntfy,
        ntfy_cooldown: Mutex::new(ntfy::Cooldown::default()),
        forwards: Mutex::new(crate::remote::Forwards::default()),
        unshared_hosts: Mutex::default(),
        remote_transfers: Mutex::new(crate::remote::Transfers::default()),
        local_history,
        turns: Mutex::new(HashMap::new()),
        done_today: Mutex::new(crate::relay::DoneToday::default()),
        remote_reply,
        remote_relay,
    });
    ntfy::spawn(ntfy_data, ntfy_rx, Arc::downgrade(&shared));
    // Hook events spooled while no daemon answered.
    shared.drain_hook_spool();
    Started {
        shared,
        history_rx,
        alert_rx,
        local_history_rx,
    }
}

/// The accept loop's wake socketpair. `tx` stays alive for the daemon's
/// lifetime; the notification waker writes through a clone of it.
pub(crate) struct Waker {
    _tx: transport::Stream,
    pub(crate) rx: transport::Stream,
    /// Draining through a clone: the poll set borrows `rx` while a wake
    /// needs a mutable drain handle on the same socket buffer.
    pub(crate) drain: transport::Stream,
}

/// A socketpair wakes the accept loop when a notification waiter needs
/// Cocoa run-loop pumping or has finished.
pub(crate) fn install_waker() -> Result<Waker> {
    let (wake_tx, wake_rx) = transport::pair()?;
    wake_tx.set_nonblocking(true)?;
    wake_rx.set_nonblocking(true)?;
    let wake_drain = wake_rx.try_clone()?;
    notifications::set_waker({
        let wake_tx = Mutex::new(wake_tx.try_clone()?);
        move || {
            if let Ok(mut guard) = wake_tx.lock() {
                let _ = guard.write(&[1u8]);
            }
        }
    });
    Ok(Waker {
        _tx: wake_tx,
        rx: wake_rx,
        drain: wake_drain,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, fs, path::Path};

    /// Settings → iPhone app shows Terminal access, the scopes and
    /// Activity only when the daemon advertises `remote-terminal-v1`.
    #[test]
    fn daemon_advertises_iphone_terminal_access() {
        let mut state = State::default();
        advertise(&mut state, false).unwrap();
        for capability in [
            terminator_core::remote_relay::CAPABILITY,
            terminator_core::remote_relay::UPDATE_CAPABILITY,
            terminator_core::remote_relay::terminal::CAPABILITY,
        ] {
            assert!(
                state.capabilities.iter().any(|c| c == capability),
                "{capability} is not advertised"
            );
        }
    }

    /// Every `*CAPABILITY*` string constant in the workspace is offered to the
    /// GUI (`advertise`) or to the phone (`relay::ops_types::capabilities`), so
    /// no client gates on a capability the daemon never announces.
    #[test]
    fn every_capability_constant_is_offered_to_clients() {
        let mut state = State::default();
        advertise(&mut state, false).unwrap();
        let mut advertised: BTreeSet<&str> =
            state.capabilities.iter().map(String::as_str).collect();
        // `advertise` adds this one only with a catalog; the test harness has none.
        advertised.insert(terminator_core::generations::CAPABILITY);
        let phone = crate::relay::ops_types::capabilities(true);
        // The GUI announces this one to `ctl` clients; no daemon request gates on it.
        let client = [terminator_core::ui_control::CAPABILITY];
        let found = capability_constants();
        assert!(
            found.len() >= 40,
            "capability scan found only {} constants: {found:?}",
            found.len()
        );
        let missing: Vec<&String> = found
            .iter()
            .filter(|value| {
                !advertised.contains(value.as_str())
                    && !phone.iter().any(|c| c == *value)
                    && !client.contains(&value.as_str())
            })
            .collect();
        assert!(
            missing.is_empty(),
            "capabilities defined but never advertised: {missing:?}"
        );
    }

    /// Literal capability values from the capability constants in `crates/*/src`.
    fn capability_constants() -> BTreeSet<String> {
        fn walk(directory: &Path, out: &mut BTreeSet<String>) {
            let Ok(entries) = fs::read_dir(directory) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|kind| kind == "rs") {
                    let source = fs::read_to_string(&path).unwrap();
                    for line in source.lines() {
                        if line.trim_start().starts_with("//")
                            || !line.contains("const ")
                            || !line.contains("CAPABILITY")
                        {
                            continue;
                        }
                        let Some((_, value)) = line.split_once("= \"") else {
                            continue;
                        };
                        let Some((value, _)) = value.split_once('"') else {
                            continue;
                        };
                        out.insert(value.to_owned());
                    }
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let mut out = BTreeSet::new();
        for entry in fs::read_dir(crates).unwrap().flatten() {
            let source = entry.path().join("src");
            if source.is_dir() {
                walk(&source, &mut out);
            }
        }
        out
    }
}
