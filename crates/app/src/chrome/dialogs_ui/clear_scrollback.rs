//! The "Clear saved scrollback" confirmation. The pane menu, the key and
//! Find Action all open it; only its Clear button deletes the output.
use crate::*;

impl App {
    /// Key and Find Action: asks for the focused terminal.
    pub(crate) fn clear_active_scrollback(&mut self) {
        self.clear_scrollback.clone_from(&self.active_session);
    }

    pub(super) fn clear_scrollback_dialog(&mut self, ctx: &egui::Context) {
        let Some(sid) = self.clear_scrollback.clone() else {
            return;
        };
        let Some(label) = self
            .state
            .sessions
            .iter()
            .find(|session| session.id == sid)
            .map(|session| session.label.clone())
        else {
            self.clear_scrollback = None;
            return;
        };
        let window = self.popups.window(ctx, "Clear saved scrollback");
        let dialog = appearance::Confirm::new(
            format!("Clear the saved output of “{label}”? You cannot undo this."),
            "",
        )
        .cancel(appearance::ConfirmButton::new("Cancel").id("cancel-clear-scrollback"))
        .destructive(appearance::ConfirmButton::new("Clear").id("confirm-clear-scrollback"));
        let Some(answer) = appearance::confirm(ctx, window, dialog, |_| {}) else {
            return;
        };
        self.clear_scrollback = None;
        if answer == appearance::ConfirmAnswer::Destructive {
            self.texts.remove(&format!("history:{sid}"));
            self.send(Request::ClearHistory { session: Some(sid) });
        }
    }
}
