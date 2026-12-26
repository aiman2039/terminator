//! OS calls that still need `unsafe`: `pre_exec`, macOS `proc_pidinfo`, macOS memory
//! pressure (`host_statistics64`, `sysctlbyname`), Accessibility, and the
//! memory-mapped VNC framebuffer shared by the daemon and the GUI.
//! Sparkle stays in `terminator-updater`. Every other Terminator crate forbids `unsafe`.

#[cfg(windows)]
mod console;
#[cfg(windows)]
mod handle;
#[cfg(unix)]
mod local_time;
#[cfg(unix)]
mod peer_uid;
mod pressure;
#[cfg(unix)]
mod ready;
mod session;
mod shm;
#[cfg(windows)]
mod windows_acl;

#[cfg(unix)]
pub use local_time::seconds_until_tomorrow_at;

#[cfg(target_os = "macos")]
mod threads;

#[cfg(windows)]
pub use console::{RawMode, dimensions};
#[cfg(windows)]
pub use handle::socket_into_handle;
#[cfg(unix)]
pub use peer_uid::unix_peer_uid;
pub use pressure::{MemoryPressure, PressureLevel, memory_pressure};
#[cfg(unix)]
pub use ready::write_ready;
#[cfg(target_os = "linux")]
mod exchange;
#[cfg(target_os = "linux")]
pub use exchange::{can_write_dir, rename_exchange};
#[cfg(target_os = "linux")]
pub use session::clear_cloexec_in_child;
pub use session::{detach_session, double_fork_setsid};
pub use shm::{FrameRect, SharedFrameReader, SharedFrameWriter};
#[cfg(windows)]
pub use windows_acl::{PolicyTrustError, policy_file_trust, policy_path_trust};

#[cfg(target_os = "macos")]
pub use threads::all_threads_waiting;

#[cfg(all(target_os = "macos", feature = "desktop"))]
mod desktop;
#[cfg(all(target_os = "macos", feature = "desktop"))]
pub use desktop::{
    ax_copy_attribute, ax_perform, ax_primary_window, ax_set_attribute, dictionary_value,
    preflight_post_event_access, window_dictionaries,
};
