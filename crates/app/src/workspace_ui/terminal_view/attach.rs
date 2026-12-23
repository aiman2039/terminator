//! Attaches a session's terminal: a helper process that streams the PTY of
//! the session service into a [`TerminalBackend`].
use super::*;

impl App {
    /// Attaches `session` at `size`. The error text says why it failed;
    /// the retry budget records it.
    pub(super) fn attach_terminal(
        &mut self,
        ctx: &egui::Context,
        session: &Session,
        size: egui_term::TerminalSize,
    ) -> Result<(), String> {
        let attached = self.new_terminal_backend(ctx, session, size);
        if let Err(message) = &attached {
            self.record_attach_failure(&session.id, message);
        }
        attached
    }

    /// Attaches a terminal that no pane shows, at the size it has now, so
    /// its program sees no resize.
    pub(crate) fn attach_hidden_terminal(
        &mut self,
        ctx: &egui::Context,
        session: &Session,
    ) -> Result<(), String> {
        let cells = egui::vec2(
            f32::from(session.cols.max(1)),
            f32::from(session.rows.max(1)),
        );
        let size = egui_term::TerminalSize::from_pane(cells, egui::Vec2::splat(1.0).into());
        self.attach_terminal(ctx, session, size)
    }

    fn new_terminal_backend(
        &mut self,
        ctx: &egui::Context,
        session: &Session,
        size: egui_term::TerminalSize,
    ) -> Result<(), String> {
        let sid = &session.id;
        let id = self.next_backend;
        self.next_backend = self.next_backend.saturating_add(1);
        let owner = self
            .state
            .generations
            .iter()
            .find(|g| g.owner.id == session.generation);
        let endpoint = owner
            .map(|g| g.owner.paths())
            .unwrap_or_else(|| self.paths.clone());
        let helper = owner
            .and_then(|g| g.helper.clone())
            .map(Ok)
            .unwrap_or_else(|| installation::attachment_helper(&self.state))
            .map_err(|e| format!("Cannot load terminal helper: {e}"))?;
        let settings = egui_term::BackendSettings {
            shell: helper.to_string_lossy().into(),
            args: vec![
                "attach".into(),
                sid.clone(),
                endpoint.data.to_string_lossy().into(),
                endpoint.runtime.to_string_lossy().into(),
            ],
            working_directory: None,
            size,
        };
        let backend = TerminalBackend::new(id, ctx.clone(), self.pty_tx.clone(), settings)
            .map_err(|e| format!("Cannot attach terminal: {e}"))?;
        self.attach_started.insert(sid.clone(), Instant::now());
        self.backends.insert(sid.clone(), backend);
        self.backend_ids.insert(id, sid.clone());
        Ok(())
    }

    fn record_attach_failure(&mut self, sid: &str, message: &str) {
        self.attach_budget
            .entry(sid.to_owned())
            .or_default()
            .record_failure(Instant::now());
        self.attach_error.insert(sid.to_owned(), message.to_owned());
    }
}
