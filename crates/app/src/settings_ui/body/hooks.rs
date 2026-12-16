use crate::*;

impl App {
    pub(super) fn hook_settings(&mut self, ui: &mut egui::Ui) {
        settings_controls::sub_heading(ui, "Hooks");
        ui.weak("Agents are launched manually. Install hooks so Terminator can show waiting and done states.");
        if let Some(message) = &self.hook_feedback {
            ui.label(message);
        }
        egui::Grid::new("hook-settings")
            .num_columns(6)
            .show(ui, |ui| {
                for kind in terminator_integrations::AGENTS {
                    self.hook_row(ui, kind);
                }
            });
        ui.weak("See docs/INTEGRATIONS.md for event limitations.");
        ui.weak("Cursor reports completion and errors. Its permission and question dialogs have no notification hook. Select Completed under OS notifications to show completion alerts.");
        ui.weak("Copilot reports working and done only: its permission and notification hooks give no event name.");
        ui.add_space(8.0);
        self.statusline_source(ui);
        ui.add_space(8.0);
        self.hello_test_buttons(ui);
    }

    /// Opt-in Claude Code status-line source for the Usage tool.
    fn statusline_source(&mut self, ui: &mut egui::Ui) {
        let installed = self.statusline_installed;
        ui.horizontal(|ui| {
            ui.label("Claude Code usage (status line)");
            self.install_controls(ui, installed, Job::StatusLine);
        });
        ui.weak("Reads the 5-hour and weekly usage Claude Code gives its status line. Your own status line keeps working; Remove restores it.");
    }

    fn hook_row(&mut self, ui: &mut egui::Ui, kind: &str) {
        let installed = self.hook_status.get(kind).copied();
        let binary = self.settings_agent_binary(kind);
        ui.label(kind);
        match binary {
            Some(path) => {
                ui.scope(|ui| {
                    settings_controls::status_badge(ui, "Detected", true);
                })
                .response
                .on_hover_text(path.display().to_string());
            }
            None => settings_controls::status_badge(ui, "Not on PATH", false),
        }
        let path = terminator_integrations::settings_path(
            Path::new(&std::env::var("HOME").unwrap_or_default()),
            kind,
        );
        self.install_controls(ui, installed, |remove| {
            Job::Install(kind.to_string(), remove)
        })
        .on_hover_text(path.display().to_string());
        if ui.button("Test notification")
            .on_hover_text("Send a sample Waiting input event with saved settings. This does not run the agent or its hooks.")
            .clicked()
        {
            self.send_hello_test(&[kind]);
        }
        ui.end_row();
    }

    /// Status text and Install/Repair and Remove buttons. `job` builds the
    /// install (`false`) or remove (`true`) job; the status is read again
    /// after it. Returns the status label for a hover text.
    fn install_controls(
        &mut self,
        ui: &mut egui::Ui,
        installed: Option<bool>,
        job: impl Fn(bool) -> Job,
    ) -> egui::Response {
        let status = ui.weak(match installed {
            Some(true) => "Configured",
            Some(false) => "Not configured",
            None => "Checking…",
        });
        let label = if installed == Some(true) {
            "Repair"
        } else {
            "Install"
        };
        for (remove, clicked) in [
            (false, ui.button(label).clicked()),
            (
                true,
                ui.add_enabled(installed == Some(true), egui::Button::new("Remove"))
                    .clicked(),
            ),
        ] {
            if clicked {
                let action = job(remove);
                if let Job::Install(kind, _) = &action {
                    let verb = if remove { "Remove" } else { label };
                    self.hook_feedback = Some(format!("{verb} {kind} hooks…"));
                }
                if self.jobs.send(action).is_err() {
                    self.hook_feedback = Some("Could not start the hook update.".into());
                    continue;
                }
                let _ = self.jobs.send(Job::HookStatus);
            }
        }
        status
    }

    fn hello_test_buttons(&mut self, ui: &mut egui::Ui) {
        if !self.field_visible("hello test", "hello test verify notification") {
            return;
        }
        ui.weak("Send a hello from every agent to a live terminal. Uses saved settings; Apply notification changes first.");
        ui.horizontal(|ui| {
            let hello = ui.button("Send hello from all agents");
            #[cfg(feature = "test-support")]
            diagnostics::record(ui.ctx(), "hook-send-hello", hello.rect);
            if hello.clicked() {
                self.send_hello_test(&terminator_integrations::AGENTS);
            }
            let copy = ui.button("Copy hello command");
            #[cfg(feature = "test-support")]
            diagnostics::record(ui.ctx(), "hook-copy-hello", copy.rect);
            if copy.clicked() {
                let helper = std::env::current_exe()
                    .map(|exe| exe.with_file_name("terminator-hook").display().to_string())
                    .unwrap_or_else(|_| "terminator-hook".into());
                ui.ctx().copy_text(notify_test::hello_command(&helper));
                self.info =
                    Some("Hello command copied. Paste it inside a Terminator terminal.".into());
            }
        });
    }

    fn send_hello_test(&mut self, agents: &[&str]) {
        let live = |id: &str| {
            self.state
                .sessions
                .iter()
                .any(|s| s.id == id && s.lifecycle.live())
        };
        let sid = self
            .active_session
            .clone()
            .filter(|id| live(id))
            .or_else(|| {
                self.state
                    .sessions
                    .iter()
                    .find(|s| s.lifecycle.live())
                    .map(|s| s.id.clone())
            });
        let Some(sid) = sid else {
            self.hook_feedback = Some("Open a terminal first, then test the notification.".into());
            self.error
                .set("Open a terminal first, then send the hello test.");
            return;
        };
        let label = self
            .state
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .map(|s| s.label.clone())
            .unwrap_or_default();
        for event in notify_test::hello_events(&sid, agents) {
            self.send(Request::Hook(event));
        }
        let source = match agents {
            [kind] => kind.to_string(),
            _ => format!("{} agents", agents.len()),
        };
        let mut note = format!("Sent hello from {source} to '{label}'. Check the Agents inbox.");
        if !self
            .state
            .settings
            .events
            .contains(&AgentState::WaitingInput)
        {
            note.push_str(
                " Waiting input is off in saved Notifications → Events, so enable it and Apply.",
            );
        } else if !(self.state.settings.ntfy_enabled
            && !self.state.settings.ntfy_channel.is_empty())
        {
            note.push_str(" ntfy is off in saved settings, so phones stay silent.");
        }
        self.hook_feedback = Some(note.clone());
        self.info = Some(note);
    }
}
