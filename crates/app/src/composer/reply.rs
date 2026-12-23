//! Reply on an inbox card: the composer for an agent that waits for input,
//! without leaving the present tab. The agent's terminal may be hidden or
//! not attached yet, so Reply attaches it and keeps it attached until the
//! prompt went.
use super::Composer;
use crate::App;
use eframe::egui;
use std::time::Duration;
use terminator_core::AgentState;

/// How long a terminal stays attached after a prompt went into it.
const PASTED_KEEP: Duration = Duration::from_secs(10);

const ENDED: &str = "The agent is no longer running";
const PERMISSION: &str = "The agent asks for a permission. Answer it in its terminal";

impl App {
    /// Opens the composer for the inbox card that asked for a reply.
    pub(super) fn open_requested_reply(&mut self, ctx: &egui::Context) {
        let Some(target) = self.composer.reply.take() else {
            return;
        };
        if self.asks_permission(&target) {
            self.info = Some(format!("{PERMISSION}."));
            return;
        }
        if !self.backends.contains_key(&target)
            && self.present_session(&target).live
            && let Some(session) = self.state.sessions.iter().find(|s| s.id == target).cloned()
            && session.lifecycle.live()
            && let Err(message) = self.attach_hidden_terminal(ctx, &session)
        {
            self.info = Some(message);
            return;
        }
        self.open_composer_for(target.clone());
        if let Some(open) = &mut self.composer.open
            && open.target == target
        {
            open.stay = true;
        }
    }

    /// The agent's newest hook state is a permission prompt. A pasted text
    /// could answer it.
    fn asks_permission(&self, session: &str) -> bool {
        self.hook_agent_state(session) == Some(AgentState::WaitingPermission)
    }

    /// The agent of the open composer still runs in an attached terminal.
    pub(super) fn composer_ended(&self, open: &Composer) -> bool {
        !self.ask_targets().iter().any(|(id, _)| *id == open.target)
    }

    /// Why no text can go to the agent now. A reply from the inbox does
    /// not show the terminal, so it also stops at a permission prompt.
    pub(super) fn composer_block(&self, open: &Composer) -> Option<&'static str> {
        if self.composer_ended(open) {
            Some(ENDED)
        } else if open.stay && self.asks_permission(&open.target) {
            Some(PERMISSION)
        } else {
            None
        }
    }

    /// The composer needs this terminal attached, painted or not.
    pub(crate) fn composer_holds(&self, session: &str) -> bool {
        let open = self.composer.open.as_ref();
        let pasted = self.composer.pasted.as_ref();
        open.is_some_and(|open| open.target == session)
            || pasted.is_some_and(|(id, at)| id == session && at.elapsed() < PASTED_KEEP)
    }
}
