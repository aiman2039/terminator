//! The Transcript window: a header (agent, Show thinking, Reply…), the
//! turns in a scroll area that sticks to the bottom, and a Jump to latest
//! chip when the user scrolled up. Esc or the close button closes it.
//! Nothing here writes to a terminal.
use super::{Status, TranscriptView, turns};
use crate::*;
use terminator_core::agents;

/// What the user asked for in one paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Reply,
}

impl App {
    pub(crate) fn transcript_dialog(&mut self, ctx: &egui::Context) {
        if !self.transcript.open {
            return;
        }
        if !self
            .state
            .sessions
            .iter()
            .any(|s| s.id == self.transcript.session)
        {
            // The terminal is gone.
            self.transcript.close();
            return;
        }
        if self.reading_terminal(&self.transcript.session) {
            return;
        }
        self.transcript_tick();
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape))
            && !ctx.memory(|memory| memory.focused().is_some());
        let colors = turns::Colors {
            added: appearance::color(&self.theme.git_added),
            deleted: appearance::color(&self.theme.git_deleted),
            failed: appearance::color(&self.theme.status_failed),
        };
        let can_reply = self
            .ask_targets()
            .iter()
            .any(|(id, _)| *id == self.transcript.session);
        let mut view = std::mem::take(&mut self.transcript);
        let mut open = true;
        let mut act = None;
        self.popups
            .window(ctx, "Transcript")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([620.0, 560.0])
            .show(ctx, |ui| act = body(ui, &mut view, colors, can_reply));
        self.transcript = view;
        ctx.request_repaint_after(terminator_core::agents::transcript::POLL_INTERVAL);
        if !open || escape {
            self.transcript.close();
        } else if act == Some(Act::Reply) {
            self.transcript_reply();
        }
    }
}

pub(super) fn body(
    ui: &mut egui::Ui,
    view: &mut TranscriptView,
    colors: turns::Colors,
    can_reply: bool,
) -> Option<Act> {
    let mut act = None;
    ui.horizontal(|ui| {
        if let Some((agent, id)) = &view.source {
            ui.strong(agents::display_name(agent.kind()));
            ui.weak(id)
                .on_hover_text("Conversation id reported by the agent's hook");
        }
        ui.checkbox(&mut view.show_thinking, "Show thinking");
        let reply = ui
            .add_enabled(can_reply, egui::Button::new("Reply…"))
            .on_hover_text("Open the prompt composer for this terminal")
            .on_disabled_hover_text("This terminal has no running agent.");
        if reply.clicked() {
            act = Some(Act::Reply);
        }
    });
    ui.separator();
    if let Some(note) = empty_note(&view.status, view.turns.is_empty()) {
        ui.weak(note);
        return act;
    }
    let jump = std::mem::take(&mut view.jump);
    let width = ui.available_width();
    let output = egui::ScrollArea::vertical()
        .id_salt("transcript-turns")
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .max_height(ui.available_height() - 32.0)
        .show(ui, |ui| {
            ui.set_width(width - 16.0);
            turns::show(ui, view, colors);
            if jump {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        });
    let bottom = output.state.clamped_offset().y + output.inner_rect.height();
    let at_bottom = bottom >= output.content_size.y - 4.0;
    ui.horizontal(|ui| {
        if let Status::Failed(error) = &view.status {
            ui.colored_label(colors.failed, format!("Read failed: {error}"));
        }
        if !at_bottom && ui.button("Jump to latest").clicked() {
            view.jump = true;
        }
    });
    act
}

/// The text shown in place of turns, if any.
pub(super) fn empty_note(status: &Status, empty: bool) -> Option<String> {
    let note = match status {
        Status::NoId => "The agent has not reported a conversation id yet. The transcript shows once its hook reports one.".to_owned(),
        Status::Unsupported(name) => {
            format!(
                "{name} keeps no transcript file that Terminator can read. Claude Code, Codex, Connor, Cursor and Grok are supported."
            )
        }
        Status::Locating if empty => "Looking for the conversation file…".to_owned(),
        Status::NotFound if empty => {
            "No conversation file has the reported id yet. Terminator looks again every few seconds.".to_owned()
        }
        Status::Reading if empty => "No messages yet.".to_owned(),
        Status::Failed(error) if empty => format!("The conversation file could not be read: {error}"),
        _ => return None,
    };
    Some(note)
}
