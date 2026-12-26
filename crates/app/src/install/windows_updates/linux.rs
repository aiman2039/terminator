//! Linux archive auto-update: download and extract the release tarball in a
//! worker, then swap the install folder after the exit checkpoint is saved
//! and relaunch the new GUI. Package-manager installs are never replaced.

use super::linux_archive::{StagedUpdate, apply_staged_update, stage_update};
use super::{Status, WindowsUpdateCheck};
use crate::*;
use anyhow::{Context, Result};
use std::fs;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

const POLL_EVERY: Duration = Duration::from_millis(200);

#[derive(Default, Clone, PartialEq, Eq)]
pub(super) enum InstallStatus {
    #[default]
    Idle,
    Working(String),
    Failed(String),
    Ready(String),
}

impl InstallStatus {
    fn text(&self) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Working(version) => Some(format!("Installing Terminator {version}…")),
            Self::Failed(error) => Some(format!("Automatic update failed: {error}")),
            Self::Ready(version) => {
                Some(format!("Terminator {version} was installed. Restarting…"))
            }
        }
    }
}

struct InstallWorker {
    version: String,
    rx: std::sync::mpsc::Receiver<Result<tempfile::TempDir, String>>,
}

#[derive(Default)]
pub(super) struct AutoInstall {
    attempted: Option<String>,
    worker: Option<InstallWorker>,
    root: Option<PathBuf>,
    staged: Option<StagedUpdate>,
    /// Installed GUI waiting for a relaunch that failed to start.
    relaunch_exe: Option<PathBuf>,
    status: InstallStatus,
    relaunch_ready: bool,
    cancelled: bool,
}

impl AutoInstall {
    pub(super) fn reset_failed(&mut self) {
        if self.worker.is_none() && matches!(self.status, InstallStatus::Failed(_)) {
            self.attempted = None;
            self.status = InstallStatus::Idle;
            self.relaunch_ready = false;
        }
    }
}

impl WindowsUpdateCheck {
    pub(super) fn linux_install_status(&self) -> Option<String> {
        self.linux_install.status.text()
    }

    /// The version of the staged update, if one waits for exit.
    pub(crate) fn staged_linux_version(&self) -> Option<&str> {
        self.linux_install
            .staged
            .as_ref()
            .map(|staged| staged.version.as_str())
    }

    /// Applies a staged archive after the GUI exit checkpoint was saved.
    pub(crate) fn commit_linux_update(&mut self) -> Result<Option<PathBuf>> {
        if let Some(staged) = self.linux_install.staged.as_ref() {
            let exe = apply_staged_update(staged)?;
            self.linux_install.staged = None;
            self.linux_install.relaunch_exe = Some(exe.clone());
            return Ok(Some(exe));
        }
        Ok(self.linux_install.relaunch_exe.clone())
    }

    /// The new GUI's relaunch started; forget the pending executable.
    pub(crate) fn relaunch_started(&mut self) {
        self.linux_install.relaunch_exe = None;
    }

    /// Records an error while keeping a staged update or pending relaunch.
    pub(crate) fn note_linux_update_error(&mut self, reason: &str) {
        self.linux_install.status = InstallStatus::Failed(reason.to_owned());
    }

    /// Drops a staged update when the automatic quit was cancelled.
    pub(crate) fn cancel_linux_update(&mut self, reason: &str) {
        if self.linux_install.worker.is_some() {
            return;
        }
        let had_staged = self.linux_install.staged.is_some() || self.linux_install.relaunch_ready;
        let was_ready = matches!(self.linux_install.status, InstallStatus::Ready(_));
        if !had_staged && !was_ready {
            return;
        }
        self.linux_install.staged = None;
        self.linux_install.relaunch_ready = false;
        self.linux_install.status = InstallStatus::Failed(reason.to_owned());
    }

    /// Forgets an update because automatic installation was turned off.
    pub(crate) fn disable_linux_update(&mut self) {
        self.linux_install.staged = None;
        self.linux_install.root = None;
        self.linux_install.relaunch_exe = None;
        self.linux_install.relaunch_ready = false;
        self.linux_install.attempted = None;
        self.linux_install.cancelled = self.linux_install.worker.is_some();
        self.linux_install.status = InstallStatus::Idle;
    }
}

impl App {
    pub(crate) fn poll_linux_update(&mut self, ctx: &egui::Context) {
        let automatic = self.preferences.automatic_windows_update_install;
        let skipped = self.preferences.skipped_update_version.clone();
        let check = &mut self.windows_updates;
        let finished = match &check.linux_install.worker {
            Some(worker) => match worker.rx.try_recv() {
                Ok(result) => Some((worker.version.clone(), result)),
                Err(TryRecvError::Disconnected) => Some((
                    worker.version.clone(),
                    Err("Update download stopped before it finished".into()),
                )),
                Err(TryRecvError::Empty) => None,
            },
            None => None,
        };
        if let Some((version, result)) = finished {
            let root = check.linux_install.root.take().unwrap_or_default();
            check.linux_install.worker = None;
            let cancelled = std::mem::take(&mut check.linux_install.cancelled);
            let allowed = automatic && !cancelled && skipped.as_deref() != Some(version.as_str());
            match result {
                Ok(temp) if allowed => {
                    check.linux_install.staged = Some(StagedUpdate {
                        version: version.clone(),
                        temp,
                        root,
                    });
                    check.linux_install.status = InstallStatus::Ready(version);
                    check.linux_install.relaunch_ready = true;
                }
                Ok(_) => {
                    if !cancelled {
                        check.linux_install.attempted = None;
                        check.linux_install.status = InstallStatus::Idle;
                    }
                }
                Err(error) if !cancelled => {
                    check.linux_install.status = InstallStatus::Failed(error);
                }
                Err(_) => {}
            }
            ctx.request_repaint();
        }
        if automatic
            && check.linux_install.worker.is_none()
            && check.linux_install.staged.is_none()
            && check.linux_install.root.is_none()
            && let Status::Available { version, url, .. } = &check.status
            && skipped.as_deref() != Some(version.as_str())
            && check.linux_install.attempted.as_deref() != Some(version.as_str())
            && let Some(root) = archive_install_current()
        {
            start_download(check, version.to_owned(), url.to_owned(), root);
            ctx.request_repaint_after(POLL_EVERY);
        }
        if check.linux_install.worker.is_some() {
            ctx.request_repaint_after(POLL_EVERY);
        }
        if check.linux_install.relaunch_ready {
            check.linux_install.relaunch_ready = false;
            self.accept_app_quit(ctx);
        }
    }
}

fn start_download(check: &mut WindowsUpdateCheck, version: String, url: String, root: PathBuf) {
    let target = root.clone();
    let worker_version = version.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result =
            stage_update(&url, &worker_version, &target).map_err(|error| format!("{error:#}"));
        let _ = tx.send(result);
    });
    check.linux_install.attempted = Some(version.clone());
    check.linux_install.root = Some(root);
    check.linux_install.cancelled = false;
    check.linux_install.status = InstallStatus::Working(version.clone());
    check.linux_install.worker = Some(InstallWorker { version, rx });
}

/// The install folder of a release archive run, or `None` for package-manager
/// and unwritable installs.
pub(super) fn archive_install_current() -> Option<PathBuf> {
    archive_install(&std::env::current_exe().ok()?)
}

fn archive_install(exe: &Path) -> Option<PathBuf> {
    if terminator_core::distribution::package_managed(exe) {
        return None;
    }
    if exe.file_name()?.to_str()? != terminator_core::exe_name("terminator") {
        return None;
    }
    let root = exe.parent()?;
    if !terminator_sys::can_write_dir(root.parent()?) {
        return None;
    }
    [
        "terminator",
        "terminator-daemon",
        "terminator-hook",
        "terminator.desktop",
    ]
    .iter()
    .all(|name| root.join(name).is_file())
    .then(|| root.to_path_buf())
}

/// Starts a detached shell that waits for this GUI process to exit, then
/// launches the newly installed GUI.
pub(crate) fn spawn_relaunch_after_exit(exe: &Path, data: &Path) -> Result<()> {
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(data.join("restart.log"))
        .context("Cannot open restart log")?;
    let script = "n=0; while kill -0 \"$1\" 2>/dev/null; do n=$((n+1)); \
        [ \"$n\" -ge 3000 ] && exit 1; sleep 0.1; done; exec \"$2\"";
    let pid = std::process::id().to_string();
    let mut command = std::process::Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(script)
        .arg("sh")
        .arg(&pid)
        .arg(exe.as_os_str())
        .env_remove("TERMINATOR_SESSION_ID")
        .env_remove("TERMINATOR_SESSION_TOKEN")
        .current_dir(data)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let mut child = terminator_core::spawn_session_leader(command)?;
    let _ = child.wait();
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "linux_tests.rs"]
mod tests;
