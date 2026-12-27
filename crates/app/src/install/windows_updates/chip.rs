//! Status-bar "Update vX" chip. Sparkle owns macOS updates and does not tell
//! the GUI about an available release, so the chip is Windows and Linux only.

use super::chip_version;
use crate::*;

/// True when the running binary was installed by a Linux package manager
/// (`.deb`, `.rpm`, AUR, Snap, Nix, Homebrew on Linux).
pub(crate) fn package_managed_install() -> bool {
    std::env::current_exe().is_ok_and(|exe| terminator_core::distribution::package_managed(&exe))
}

/// Whether this Linux copy runs from an AppImage mount. AppImageUpdate owns
/// updates; the GUI offers the AppImage download link instead.
#[cfg(any(not(any(target_os = "macos", windows)), test))]
pub(crate) fn appimage_install() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some()
}

/// True when a Linux package manager installed this GUI (`.deb`, `.rpm`,
/// AUR): it updates only through that package manager.
fn package_managed() -> bool {
    cfg!(target_os = "linux") && package_managed_install()
}

/// The update-check toggle and optional Linux archive auto-install toggle.
/// Returns true when either changed (restart the poll timer).
#[cfg(any(not(any(target_os = "macos", windows)), test))]
pub(super) fn update_toggles(
    ui: &mut egui::Ui,
    enabled: &mut bool,
    auto_install: Option<&mut bool>,
) -> bool {
    let mut toggled = false;
    if let Some(install) = auto_install {
        if ui
            .checkbox(enabled, "Check for updates every minute")
            .changed()
        {
            if !*enabled {
                *install = false;
            }
            toggled = true;
        }
        if ui
            .checkbox(install, "Install updates and relaunch automatically")
            .on_hover_text(
                "Downloads the Linux release archive, saves files and the workspace, then \
                 restarts the app. Running sessions continue.",
            )
            .changed()
            && *install
        {
            *enabled = true;
            toggled = true;
        }
    } else if ui
        .checkbox(enabled, "Check for updates every minute")
        .changed()
    {
        toggled = true;
    }
    toggled
}

/// The chip tooltip. A package-manager install says how to update.
pub(crate) fn chip_hint(version: &str, package_managed: bool) -> String {
    if package_managed {
        format!(
            "Terminator {version} is available. This copy was installed by a package \
             manager: update it with apt, dnf, snap, nix, Homebrew on Linux or your \
             AUR helper. Click to open Settings → Updates."
        )
    } else {
        format!("Terminator {version} is available. Click to open Settings → Updates.")
    }
}

impl App {
    pub(crate) fn update_status_chip(&mut self, ui: &mut egui::Ui) {
        let Some(version) = chip_version(
            self.windows_updates.available_version(),
            self.preferences.skipped_update_version.as_deref(),
        )
        .map(str::to_owned) else {
            return;
        };
        let label = format!("Update {version}");
        let response = appearance::icon_label_button(appearance::IconLabelButtonInput {
            ui,
            icon: "Download",
            label: &label,
            height: appearance::TOOLBAR_BUTTON,
        })
        .on_hover_text(chip_hint(&version, package_managed()));
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "status-update-chip", response.rect);
        if response.clicked() {
            self.open_installation_settings();
        }
    }
}
