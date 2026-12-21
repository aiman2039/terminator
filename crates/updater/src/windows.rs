//! WinSparkle owns downloads, signature checks and installer execution.
//! Load only the DLL next to the release executable, never a PATH entry.
use eframe::egui;
use libloading::Library;
use std::{
    cell::Cell,
    ffi::{CString, c_char, c_int},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

static CONTEXT: OnceLock<egui::Context> = OnceLock::new();
static EXIT: OnceLock<super::windows_exit::Checkpoint> = OnceLock::new();
static BUSY: AtomicBool = AtomicBool::new(false);
const FEED: &str =
    "https://github.com/aiman2039/terminator/releases/latest/download/appcast-windows.xml";

type Void = unsafe extern "C" fn();
type Text = unsafe extern "C" fn(*const c_char);
type Flag = unsafe extern "C" fn(c_int);
type Callback = unsafe extern "C" fn(Option<extern "C" fn()>);

struct Api {
    // Function pointers must never outlive this DLL.
    _library: Library,
    cleanup: Void,
    manual: Void,
    background: Void,
    install: Void,
}

fn checkpoint() -> &'static super::windows_exit::Checkpoint {
    EXIT.get_or_init(Default::default)
}

extern "C" fn can_shutdown() -> c_int {
    checkpoint()
        .wait(
            || {
                if let Some(ctx) = CONTEXT.get() {
                    ctx.request_repaint();
                }
            },
            Duration::from_mins(10),
        )
        .into()
}

extern "C" fn shutdown() {
    if let Some(ctx) = CONTEXT.get() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

extern "C" fn finished() {
    BUSY.store(false, Ordering::Release);
}

extern "C" fn failed() {
    finished();
    // A completed GUI exit must finish even if the installer could not start.
    if checkpoint().approved() {
        shutdown();
    }
}

impl Api {
    fn load() -> Result<Self, String> {
        let key = option_env!("SPARKLE_PUBLIC_ED_KEY")
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .ok_or("This build has no update key. Install a published release.")?;
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        let folder = executable
            .parent()
            .ok_or("The app folder is unavailable.")?;
        let key = CString::new(key).map_err(|e| e.to_string())?;
        let feed = CString::new(FEED).map_err(|e| e.to_string())?;
        let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        // SAFETY: Load an absolute sibling path. Each signature below matches
        // the pinned WinSparkle 0.9.4 C header. WinSparkle copies setup strings;
        // the Library is retained until cleanup has stopped all its threads.
        unsafe {
            let library = Library::new(folder.join("WinSparkle.dll")).map_err(|e| e.to_string())?;
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {
                    *library
                        .get::<$ty>(concat!($name, "\0").as_bytes())
                        .map_err(|e| e.to_string())?
                };
            }
            let init = symbol!("win_sparkle_init", Void);
            let cleanup = symbol!("win_sparkle_cleanup", Void);
            let manual = symbol!("win_sparkle_check_update_with_ui", Void);
            let background = symbol!("win_sparkle_check_update_without_ui", Void);
            let install = symbol!("win_sparkle_check_update_with_ui_and_install", Void);
            let set_key = symbol!(
                "win_sparkle_set_eddsa_public_key",
                unsafe extern "C" fn(*const c_char) -> c_int
            );
            if set_key(key.as_ptr()) != 1 {
                return Err("The update key is invalid.".into());
            }
            symbol!("win_sparkle_set_appcast_url", Text)(feed.as_ptr());
            symbol!(
                "win_sparkle_set_app_details",
                unsafe extern "C" fn(*const u16, *const u16, *const u16)
            )(
                wide("Terminator").as_ptr(),
                wide("Terminator").as_ptr(),
                wide(env!("CARGO_PKG_VERSION")).as_ptr(),
            );
            // The GUI owns the minute timer. WinSparkle's minimum is one hour.
            symbol!("win_sparkle_set_automatic_check_for_updates", Flag)(0);
            symbol!(
                "win_sparkle_set_can_shutdown_callback",
                unsafe extern "C" fn(Option<extern "C" fn() -> c_int>)
            )(Some(can_shutdown));
            symbol!("win_sparkle_set_shutdown_request_callback", Callback)(Some(shutdown));
            symbol!("win_sparkle_set_error_callback", Callback)(Some(failed));
            symbol!("win_sparkle_set_did_not_find_update_callback", Callback)(Some(finished));
            symbol!("win_sparkle_set_update_cancelled_callback", Callback)(Some(finished));
            init();
            Ok(Self {
                _library: library,
                cleanup,
                manual,
                background,
                install,
            })
        }
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        checkpoint().cancel();
        // SAFETY: The library stays loaded until this call joins its workers.
        unsafe {
            (self.cleanup)();
        }
    }
}

pub struct Updater {
    api: Result<Api, String>,
    next: Cell<Instant>,
    probing: Cell<bool>,
}

fn eligible() -> bool {
    !cfg!(debug_assertions)
        && !std::env::args().any(|arg| arg == "--data-dir")
        && [
            "TERMINATOR_DATA_DIR",
            "TERMINATOR_CONFIG_DIR",
            "TERMINATOR_RUNTIME_DIR",
        ]
        .iter()
        .all(|name| std::env::var_os(name).is_none())
}

impl Updater {
    pub fn new(ctx: &egui::Context) -> Self {
        let _ = CONTEXT.set(ctx.clone());
        Self {
            api: if eligible() {
                Api::load()
            } else {
                Err("This development build does not check for updates. Install a published release.".into())
            },
            next: Cell::new(Instant::now()),
            probing: Cell::new(false),
        }
    }

    pub fn poll(&self) {}

    pub fn poll_windows(&self, checks: bool, install: bool, probe: impl FnOnce() -> Option<bool>) {
        let Ok(api) = &self.api else {
            return;
        };
        if !self.probing.get() {
            if !checks || Instant::now() < self.next.get() || BUSY.swap(true, Ordering::AcqRel) {
                return;
            }
            self.probing.set(install);
            if let Some(next) = Instant::now().checked_add(Duration::from_mins(1)) {
                self.next.set(next);
            }
        }
        if self.probing.get() {
            let Some(found) = probe() else { return };
            self.probing.set(false);
            if !checks || !install || !found {
                finished();
                return;
            }
        }
        // SAFETY: WinSparkle owns its worker/UI threads and serializes checks.
        unsafe {
            if install {
                (api.install)();
            } else {
                (api.background)();
            }
        }
    }

    pub fn check_now(&self) {
        if let Ok(api) = &self.api
            && !BUSY.swap(true, Ordering::AcqRel)
        {
            // SAFETY: Same initialized, retained library as the background check.
            unsafe {
                (api.manual)();
            }
        }
    }

    pub fn settings_windows(&self, ui: &mut egui::Ui, checks: &mut bool, install: &mut bool) {
        ui.heading("Updates");
        match &self.api {
            Ok(_) => {
                if ui
                    .checkbox(checks, "Check for updates every minute")
                    .changed()
                    && !*checks
                {
                    *install = false;
                }
                if ui.checkbox(install, "Install updates and relaunch automatically")
                    .on_hover_text("The GUI saves files and the workspace before restart. Running sessions continue.")
                    .changed() && *install {
                    *checks = true;
                }
                if ui.button("Check for Updates…").clicked() {
                    self.check_now();
                }
            }
            Err(message) => {
                ui.label(message);
            }
        }
        ui.hyperlink_to(
            "GitHub release notes",
            "https://github.com/aiman2039/terminator/releases",
        );
    }

    #[cfg(feature = "test-support")]
    pub fn available(&self) -> bool {
        self.api.is_ok()
    }
    #[cfg(feature = "test-support")]
    pub fn menu_installed(&self) -> bool {
        false
    }
}

pub fn termination_requested() -> bool {
    checkpoint().requested()
}
pub fn cancel_termination() {
    checkpoint().cancel();
}
pub fn complete_termination(ctx: &egui::Context) {
    if !checkpoint().approve() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
#[cfg(feature = "test-support")]
pub fn fixture_native_quit() {
    shutdown();
}
