use anyhow::Result;
use portable_pty::MasterPty;
use std::{
    collections::HashMap,
    io::Write,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::AtomicBool,
        mpsc::{self, SyncSender},
    },
    time::Instant,
};
use terminator_core::*;

use crate::{helper, ntfy, storage, terminal_events, vnc_session};

/// Lock shared daemon state without cascading a previous panic. A minor bug
/// in one request must degrade that connection, never poison the daemon for
/// everyone: recovered state may be partially updated, but the next mutation
/// heals it, a corrupt store is quarantined on restart, and per-connection
/// `catch_unwind` keeps the panic itself contained.
pub(crate) fn relock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) struct Runtime {
    pub(crate) parser: vt100::Parser<terminal_events::Events>,
    pub(crate) master: Box<dyn MasterPty + Send>,
    pub(crate) writer: Arc<Mutex<Box<dyn Write + Send>>>,
    pub(crate) subscribers: Vec<SyncSender<Response>>,
    pub(crate) token: String,
    pub(crate) ended: bool,
    /// The child was reaped; its PID may be reused, so never signal it.
    pub(crate) exited: bool,
    pub(crate) closing: bool,
    pub(crate) inputs_in_flight: usize,
    pub(crate) shell_executable: Option<std::path::PathBuf>,
    /// Shell integration command blocks (`command-blocks-v1`).
    pub(crate) commands: crate::commands::Commands,
    /// Caps OSC strings fed to `parser` and `commands`.
    pub(crate) osc_limit: crate::terminal_events::osc_limit::OscLimit,
    /// Gate tick of the newest client input (GUI, ctl, phone, broadcast);
    /// terminal query replies do not count (`permission-reply-v1`).
    pub(crate) last_input: u64,
    /// Phone output taps (`remote-terminal-v1`); never a channel.
    pub(crate) taps: Vec<std::sync::Weak<crate::relay::Tap>>,
}
impl Runtime {
    /// The child is still ours to signal: not reaped and not ended. Between
    /// the reap and `ended` (the output drain) its PID may already belong
    /// to another process.
    pub(crate) fn child_live(&self) -> bool {
        !self.ended && !self.exited
    }
}

/// A cloned input descriptor must not keep a failed output connection alive.
pub(crate) struct Disconnect(pub(crate) transport::Stream);
impl Drop for Disconnect {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}
pub(crate) enum HistoryJob {
    Append(String, Vec<u8>),
    Prune(u64, mpsc::Sender<Result<Vec<String>, String>>),
    Flush(mpsc::Sender<Result<(), String>>),
    Clear(Option<String>, bool, mpsc::Sender<Result<(), String>>),
}
pub(crate) struct Shared {
    pub(crate) helper: helper::Helper,
    pub(crate) catalog_paths: Option<Paths>,
    pub(crate) state: Mutex<State>,
    pub(crate) store: Mutex<storage::Store>,
    pub(crate) sessions: Mutex<HashMap<String, Arc<Mutex<Runtime>>>>,
    pub(crate) vnc_sessions: Mutex<HashMap<String, Arc<Mutex<vnc_session::VncRuntime>>>>,
    /// Remote-apps sessions by ID; lock this before any session's runtime.
    pub(crate) remote_apps: Mutex<HashMap<String, Arc<crate::remote_apps::Handle>>>,
    /// Native chats by the ID of their tab.
    pub(crate) chats: Mutex<HashMap<String, Arc<crate::chat::Handle>>>,
    pub(crate) paths: Paths,
    pub(crate) auth: String,
    pub(crate) focused: Mutex<(bool, Instant)>,
    /// Last session the GUI reported as focused, with its report time.
    pub(crate) focused_session: Mutex<Option<(String, Instant)>>,
    pub(crate) worktree_operations: Mutex<()>,
    pub(crate) terminal_operations: Mutex<()>,
    pub(crate) shutdown: AtomicBool,
    /// A deferred change waits to be persisted (see `Outcome::Deferred`).
    pub(crate) persist_pending: AtomicBool,
    /// This generation is the active owner and may hold the relay room.
    pub(crate) relay_owner: AtomicBool,
    pub(crate) history: SyncSender<HistoryJob>,
    pub(crate) alerts: SyncSender<crate::workers::Alert>,
    pub(crate) ntfy: SyncSender<ntfy::Job>,
    pub(crate) ntfy_cooldown: Mutex<ntfy::Cooldown>,
    /// Active SSH port forwards. Lock after `state`, never before.
    pub(crate) forwards: Mutex<crate::remote::Forwards>,
    /// Control sockets of hosts that refused a shared connection.
    pub(crate) unshared_hosts: Mutex<std::collections::HashSet<std::path::PathBuf>>,
    /// Background SSH project file transfers. Lock after `state`, never
    /// before.
    pub(crate) remote_transfers: Mutex<crate::remote::Transfers>,
    /// Labels and file changes for the Local History recorder.
    pub(crate) local_history: SyncSender<crate::workers::LocalHistoryJob>,
    /// Newest agent turn per terminal session, from hook events only.
    /// Memory only: a restarted daemon knows no turns.
    pub(crate) turns: Mutex<HashMap<String, terminator_core::local_history::TurnMark>>,
    /// Agent turns completed since local midnight (phone `done_today`).
    /// Memory only.
    pub(crate) done_today: Mutex<crate::relay::DoneToday>,
    /// Phone page pairing and listener status (`remote-reply-v1`).
    pub(crate) remote_reply: crate::remote_reply::Service,
    /// iPhone app relay identity, devices and status (`remote-relay-v1`).
    pub(crate) remote_relay: crate::relay::Service,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn poisoned_locks_recover_instead_of_cascading() {
        let mutex = Mutex::new(7u32);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = mutex.lock().unwrap();
            panic!("fixture panic while holding the lock");
        }));
        assert!(mutex.is_poisoned());
        // The daemon must keep serving on the recovered guard, not die on
        // the poison like `.lock().unwrap()` would.
        assert_eq!(*relock(&mutex), 7);
        *relock(&mutex) = 8;
        assert_eq!(*relock(&mutex), 8);
    }
}
