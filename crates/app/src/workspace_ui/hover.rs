use super::super::*;

#[derive(Clone, Copy)]
struct MenuModifier {
    frame: u64,
    held: bool,
    pressed: bool,
    /// The user typed or left the window: drop a file menu that still waits.
    cancelled: bool,
}

/// Typed keys, text and clipboard events.
fn typed(events: &[egui::Event]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            egui::Event::Key { pressed: true, .. }
                | egui::Event::Text(_)
                | egui::Event::Copy
                | egui::Event::Cut
                | egui::Event::Paste(_)
        )
    })
}

/// A fresh modifier press opens the menu. Holding a modifier while moving onto
/// a link, or using a keyboard chord, does not open it.
pub(super) fn advance_menu_modifier(held: bool, events: &[egui::Event]) -> (bool, bool) {
    let mut held = held;
    let mut pressed = false;
    for event in events {
        if matches!(event, egui::Event::WindowFocused(false)) {
            held = false;
            pressed = false;
        }
        if let egui::Event::ModifiersChanged(modifiers) = event {
            let next = modifiers.ctrl || modifiers.mac_cmd || modifiers.command;
            pressed |= next && !held;
            held = next;
        }
    }
    (held, pressed && !typed(events))
}

pub(crate) fn link_menu_modifier_pressed(ctx: &egui::Context) -> bool {
    menu_modifier(ctx).pressed
}

/// The user typed or left the window in this frame. The start of the frame
/// records it, before shortcuts and panes consume the events.
pub(super) fn link_menu_cancelled(ctx: &egui::Context) -> bool {
    menu_modifier(ctx).cancelled
}

fn menu_modifier(ctx: &egui::Context) -> MenuModifier {
    let key = egui::Id::unique(("terminal-link-menu-modifier", ctx.viewport_id()));
    let frame = ctx.cumulative_frame_nr();
    let previous = ctx.data(|data| data.get_temp::<MenuModifier>(key));
    if let Some(previous) = previous.filter(|previous| previous.frame == frame) {
        return previous;
    }
    let state = ctx.input(|input| {
        let (held, pressed) = advance_menu_modifier(
            previous.is_some_and(|previous| previous.held),
            &input.events,
        );
        MenuModifier {
            frame,
            held,
            pressed,
            cancelled: typed(&input.events)
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false))),
        }
    });
    ctx.data_mut(|data| data.insert_temp(key, state));
    state
}

#[derive(Clone)]
struct HoverCopy {
    session: String,
    target: services::Target,
    rects: Vec<egui::Rect>,
    layer: egui::LayerId,
    strip: bool,
    frame: u64,
}

pub(crate) struct RememberHoverCopyInput<'a> {
    pub(crate) ui: &'a egui::Ui,
    pub(crate) sid: &'a str,
    pub(crate) target: &'a services::Target,
    pub(crate) rects: Vec<egui::Rect>,
    pub(crate) strip: bool,
}

impl App {
    pub(crate) fn remember_hover_copy(&self, input: RememberHoverCopyInput<'_>) {
        let RememberHoverCopyInput {
            ui,
            sid,
            target,
            rects,
            strip,
        } = input;

        let key = egui::Id::unique(("terminal-hover-copy", ui.ctx().viewport_id()));
        let hover = HoverCopy {
            session: sid.to_owned(),
            target: target.clone(),
            rects,
            layer: ui.layer_id(),
            strip,
            frame: ui.ctx().cumulative_frame_nr(),
        };
        ui.ctx().data_mut(|data| data.insert_temp(key, hover));
    }

    /// Run before any terminal forwards keys, including an unfocused hovered
    /// pane. Use the path that was underlined in the last visible frame.
    pub(crate) fn copy_hovered_terminal_path(&self, ctx: &egui::Context) {
        if !ctx.input(|input| clipboard::terminal_copy_requested(&input.events, input.modifiers))
            || self.text_input_focused(ctx)
            || self.active_session.as_ref().is_some_and(|sid| {
                self.backends
                    .get(sid)
                    .is_some_and(|backend| backend.last_content().has_selection())
            })
        {
            return;
        }
        let key = egui::Id::unique(("terminal-hover-copy", ctx.viewport_id()));
        let Some(hover) = ctx.data(|data| data.get_temp::<HoverCopy>(key)) else {
            return;
        };
        let enabled = if hover.strip {
            self.strip_terminal_copy_enabled(&hover.session)
        } else if ctx.viewport_id() != egui::ViewportId::ROOT {
            self.float_terminal_copy_enabled(&hover.session)
        } else {
            self.terminal_copy_enabled(&hover.session)
        };
        if !enabled {
            return;
        }
        let target = if let Some(popup) = &self.hover_popup {
            if popup.session != hover.session {
                return;
            }
            &popup.target
        } else {
            let frame = ctx.cumulative_frame_nr();
            let fresh = hover.frame == frame || hover.frame.checked_add(1) == Some(frame);
            if !fresh
                || !ctx.pointer_hover_pos().is_some_and(|pos| {
                    hover.rects.iter().any(|rect| rect.contains(pos))
                        && ctx.layer_id_at(pos) == Some(hover.layer)
                })
            {
                return;
            }
            &hover.target
        };
        if let Some(text) = ctx.input_mut(|input| {
            clipboard::take_terminal_copy(&mut input.events, input.modifiers, &target.display())
        }) {
            ctx.copy_text(text);
        }
    }

    pub(crate) fn dismiss_hover_popup(&mut self, ctx: &egui::Context) {
        if let Some(_popup) = self.hover_popup.take() {
            #[cfg(feature = "test-support")]
            crate::console::Console::err(format_args!(
                "Terminal file menu dismissed: {}",
                _popup.target.display()
            ));
        }
        ctx.request_repaint();
    }

    pub(crate) fn terminal_input_enabled(&self, sid: &str) -> bool {
        self.terminal_copy_enabled(sid)
            && self.hover_popup.is_none()
            && !self.hover_popup_blocks_input
    }

    pub(crate) fn terminal_copy_enabled(&self, sid: &str) -> bool {
        !self.picker.busy()
            && !self.center_covers_workspace()
            && !self.command_dialog_open()
            && !self.notice_detail_modal_open()
            && !self.close_confirm_blocks_input()
            && !self.editor_close_sessions.contains(sid)
            && !self.rename_blocks_input()
    }

    /// Terminals docked in the IDE strip stay interactive while a center-only
    /// view (Settings, Player, palette, or search) covers the main workspace.
    /// True modals still suspend them.
    pub(crate) fn strip_terminal_input_enabled(&self, sid: &str) -> bool {
        self.strip_terminal_copy_enabled(sid)
            && self.hover_popup.is_none()
            && !self.hover_popup_blocks_input
    }

    pub(crate) fn strip_terminal_copy_enabled(&self, sid: &str) -> bool {
        !self.picker.busy()
            && !self.notice_detail_modal_open()
            && !self.close_confirm_blocks_input()
            && !self.editor_close_sessions.contains(sid)
            && !self.rename_blocks_input()
            && self.worktree_remove.is_none()
            && !self.popups.confirm_open()
    }

    /// Terminals in floating windows live outside the main window, so the
    /// same center-only views never cover them. Same gate shape as the
    /// strip: true modals still suspend them.
    pub(crate) fn float_terminal_input_enabled(&self, sid: &str) -> bool {
        self.float_terminal_copy_enabled(sid)
            && self.hover_popup.is_none()
            && !self.hover_popup_blocks_input
    }

    pub(crate) fn float_terminal_copy_enabled(&self, sid: &str) -> bool {
        !self.picker.busy()
            && !self.notice_detail_modal_open()
            && !self.close_confirm_blocks_input()
            && !self.editor_close_sessions.contains(sid)
            && !self.rename_blocks_input()
            && self.worktree_remove.is_none()
            && !self.popups.confirm_open()
    }

    /// Copy is local to the selected terminal. A file menu may block PTY input
    /// while the terminal's selection remains available to the clipboard.
    pub(crate) fn copy_terminal_selection(&self, ctx: &egui::Context, sid: &str) {
        // A focused Explorer tree copies file paths, not the terminal text.
        if self.active_session.as_deref() != Some(sid)
            || self.text_input_focused(ctx)
            || crate::native_editor::explorer_has_focus(ctx)
        {
            return;
        }
        let Some(backend) = self.backends.get(sid) else {
            return;
        };
        // Build the text only for an actual copy, fresh from the terminal.
        if !backend.last_content().has_selection()
            || !ctx
                .input(|input| clipboard::terminal_copy_requested(&input.events, input.modifiers))
        {
            return;
        }
        let selection = backend.selectable_content();
        if selection.is_empty() {
            return;
        }
        if let Some(text) = ctx.input_mut(|input| {
            clipboard::take_terminal_copy(&mut input.events, input.modifiers, &selection)
        }) {
            ctx.copy_text(text);
        }
    }

    /// A pointer press on a terminal. Drops the Explorer name field's keyboard
    /// focus without saving or cancelling that prompt.
    pub(crate) fn terminal_pressed(&mut self, ctx: &egui::Context, sid: &str) {
        self.name_prompt_focus = false;
        if let Some(id) = self.name_prompt_widget {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }
        if let Some(preview) = self.markdown.entries.get_mut(sid) {
            preview.editor_focused = true;
        }
        self.focus_terminal(sid.to_owned());
        self.send(Request::Focus {
            session: sid.to_owned(),
        });
    }

    pub(crate) fn terminal_status_color(&self, session: &Session) -> Option<egui::Color32> {
        let presented = self.present_session(&session.id);
        let theme = &self.theme;
        if let Some(state) = presented.lifecycle {
            return Some(crate::sidebar_ui::state_color(state, theme));
        }
        session
            .lifecycle
            .live()
            .then(|| appearance::color(&theme.status_running))
    }

    /// The branch a pane caption shows: only one that differs from the
    /// window header's branch, which already names the project's branch.
    pub(crate) fn pane_branch(&self, cwd: &std::path::Path) -> Option<String> {
        let header = self
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.branch.as_deref());
        self.branch_at(cwd)
            .filter(|branch| Some(branch.as_str()) != header)
    }

    pub(crate) fn branch_at(&self, cwd: &std::path::Path) -> Option<String> {
        if let Some(metadata) = &self.metadata
            && metadata.cwd == cwd
        {
            return metadata.branch.clone().filter(|branch| !branch.is_empty());
        }
        self.context.as_ref().and_then(|context| {
            (context.cwd == cwd && !context.branch.is_empty()).then(|| context.branch.clone())
        })
    }
}
