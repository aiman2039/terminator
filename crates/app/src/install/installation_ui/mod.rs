//! Recovery uses the ordinary session navigation and safe idle restart paths.
pub(crate) mod service_op;
mod settings;
mod support_report;
#[cfg(test)]
mod tests;

use crate::*;

impl App {
    pub(crate) fn installation_problem(&self) -> bool {
        self.installation_error.is_some() || self.state.attachment_helper_available == Some(false)
    }

    pub(crate) fn open_installation_settings(&mut self) {
        self.open_settings();
        self.settings_section = SettingsSection::Updates;
    }

    /// "Check for Updates…" from the header menu or the palette. Outside
    /// macOS and Windows use their native updater; Linux checks releases.
    pub(crate) fn check_for_updates(&mut self) {
        #[cfg(windows)]
        self.updater.check_now();
        #[cfg(any(not(any(target_os = "macos", windows)), test))]
        self.windows_updates.check_now();
        self.open_installation_settings();
    }

    /// Header "More" menu item. macOS has it in the native app menu.
    pub(crate) fn header_updates_menu(&mut self, ui: &mut egui::Ui) -> bool {
        if cfg!(target_os = "macos") {
            return false;
        }
        let clicked = appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: "Check for Updates…",
            icon: "RefreshCw",
            shortcut: "",
        })
        .clicked();
        if clicked {
            self.check_for_updates();
        }
        clicked
    }

    pub(crate) fn maybe_upgrade_idle_daemon(&mut self) {
        if self.exit.active()
            || !self.connected
            || self.service_op != ServiceOp::Idle
            || !can_retire_daemon(&self.state)
            || self.automatic_repair_attempt.as_ref() == Some(&self.state.generation)
        {
            return;
        }
        // One automatic attempt per generation; failures remain manually retryable.
        self.automatic_repair_attempt = Some(self.state.generation.clone());
        self.begin_installation_repair();
    }

    pub(crate) fn restart_session_button(&mut self, ui: &mut egui::Ui, small: bool) {
        if !self.connected || !can_restart_service(&self.state) {
            return;
        }
        let label = if self.service_op == ServiceOp::Restarting {
            "Restarting…"
        } else {
            "Stop all sessions and restart"
        };
        let enabled = self.service_op == ServiceOp::Idle && !self.exit.active();
        let response = if small {
            ui.add_enabled(enabled, egui::Button::new(label).small())
        } else {
            ui.add_enabled(enabled, egui::Button::new(label))
        };
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "restart-session-service", response.rect);
        if response.clicked() {
            self.ask_session_restart();
        }
    }

    /// Open the restart confirmation, unless another operation runs.
    pub(crate) fn ask_session_restart(&mut self) {
        if self.service_op == ServiceOp::Idle {
            self.service_op = ServiceOp::ConfirmingRestart;
        }
    }

    pub(crate) fn cancel_session_restart(&mut self) {
        if self.service_op == ServiceOp::ConfirmingRestart {
            self.service_op = ServiceOp::Idle;
        }
    }

    pub(crate) fn begin_session_restart(&mut self) {
        if self.service_op.running() {
            return;
        }
        // Confirmed or refused, the confirmation closes.
        self.service_op = ServiceOp::Idle;
        if self.exit.active() || !can_restart_service(&self.state) {
            return;
        }
        match self.jobs.send(Job::RestartSessionService(
            recovery::RestartInventory::capture(&self.state),
        )) {
            Ok(()) => self.service_op = ServiceOp::Restarting,
            Err(()) => {
                self.error
                    .set("Restart worker disconnected. Reopen Terminator to retry.");
            }
        }
    }

    pub(crate) fn begin_installation_repair(&mut self) {
        if self.service_op.running()
            || !self.connected
            || (!can_retire_daemon(&self.state) && self.state.generations.is_empty())
        {
            return;
        }
        self.finish_rename(true);
        match self.exit_checkpoint() {
            Ok(checkpoint) => {
                match self.jobs.send(Job::RepairInstallation(
                    self.state.generation.clone(),
                    checkpoint,
                )) {
                    Ok(()) => self.service_op = ServiceOp::Repairing,
                    Err(()) => {
                        self.error
                            .set("Installation worker disconnected. Reopen Terminator to retry.");
                    }
                }
            }
            Err(error) => {
                self.error
                    .set(format!("Could not save workspace before repair: {error:#}"));
            }
        }
    }

    /// The GUI has loaded daemon state before but the snapshot poller can no
    /// longer reach the session service (reboot, crash, or a wiped runtime
    /// directory). Session records and window-close persistence are stale
    /// until the service is started again.
    pub(crate) fn service_disconnected(&self) -> bool {
        self.state_loaded && !self.connected
    }

    /// Terminal tabs without a matching session record in the latest daemon
    /// state. Only reported while connected so a stale snapshot never prunes
    /// tabs whose sessions may still exist.
    pub(crate) fn unavailable_tabs(&self) -> Vec<String> {
        if !self.connected {
            return Vec::new();
        }
        // Borrow the current IDs once. Session creation can also update the
        // list between daemon snapshots.
        let sessions: std::collections::HashSet<_> = self
            .state
            .sessions
            .iter()
            .map(|session| session.id.as_str())
            .collect();
        let mut missing: Vec<String> = self
            .layouts
            .values()
            // Every top-level tab, not only the active one (Deref).
            .flat_map(|workspace| &workspace.tabs)
            .flat_map(|group| group.layout.iter_all_tabs())
            .chain(
                self.preferences
                    .ide_strip_docks
                    .0
                    .values()
                    .flat_map(egui_dock::DockState::iter_all_tabs),
            )
            .chain(
                self.floating
                    .iter()
                    .filter_map(|window| window.dock.as_ref())
                    .flat_map(egui_dock::DockState::iter_all_tabs),
            )
            .filter_map(|(_, tab)| match tab {
                Tab::Terminal(sid) if !sessions.contains(sid.as_str()) => Some(sid.clone()),
                _ => None,
            })
            .collect();
        missing.sort();
        missing.dedup();
        missing
    }

    pub(crate) fn start_service_button(&mut self, ui: &mut egui::Ui, small: bool) {
        if !self.service_disconnected() {
            return;
        }
        let label = if self.service_op == ServiceOp::Starting {
            "Starting…"
        } else {
            "Start session service"
        };
        let enabled = !self.service_op.running() && !self.exit.active();
        let response = if small {
            ui.add_enabled(enabled, egui::Button::new(label).small())
        } else {
            ui.add_enabled(enabled, egui::Button::new(label))
        };
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "start-session-service", response.rect);
        if response.clicked() {
            self.begin_service_start();
        }
    }

    pub(crate) fn begin_service_start(&mut self) {
        if self.service_op.running() || self.connected {
            return;
        }
        match self.jobs.send(Job::StartSessionService) {
            Ok(()) => self.service_op = ServiceOp::Starting,
            Err(()) => {
                self.error
                    .set("Service worker disconnected. Reopen Terminator to retry.");
            }
        }
    }

    /// Queue a pane close for a session with no daemon record.
    ///
    /// `paint_dock` checks the workspace out of `layouts`. `remove_tab`
    /// only walks `layouts`, so a direct close from the pane body misses
    /// the visible tab and it reappears on check-in.
    pub(crate) fn queue_unavailable_tab_close(&mut self, sid: &str) {
        self.pending_unavailable_close.push(sid.to_owned());
    }

    pub(crate) fn drain_pending_unavailable_close(&mut self) {
        let pending = std::mem::take(&mut self.pending_unavailable_close);
        for sid in &pending {
            self.remove_tab(sid);
        }
    }

    pub(crate) fn close_unavailable_tabs(&mut self) {
        let missing = self.unavailable_tabs();
        if missing.is_empty() {
            return;
        }
        for sid in &missing {
            self.remove_tab(sid);
        }
        self.info = Some(match missing.len() {
            1 => "Closed 1 tab without a session record.".into(),
            n => format!("Closed {n} tabs without a session record."),
        });
    }

    /// Drop terminal tabs whose session record is gone, without a message.
    ///
    /// Runs after state updates so a tab left behind by a pruned (ended,
    /// non-resumable) session disappears on its own. The explicit
    /// [`Self::close_unavailable_tabs`] remains for the Info action.
    pub(crate) fn prune_unavailable_tabs(&mut self) {
        let missing = self.unavailable_tabs();
        self.unavailable_tab_count = if missing.is_empty() {
            0
        } else {
            for sid in missing {
                self.remove_tab(&sid);
            }
            self.unavailable_tabs().len()
        };
    }
}
