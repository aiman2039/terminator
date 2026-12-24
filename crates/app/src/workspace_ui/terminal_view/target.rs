use super::super::super::*;
use super::super::hover::link_menu_cancelled;
use super::super::viewer::Viewer;
use super::TerminalFrame;
use egui_term::TerminalBackend;

/// The link target under the pointer this frame, and its resolve key.
pub(super) struct HoverTarget {
    target: Option<egui_term::LinkTarget>,
    pub(super) token: String,
    key: String,
    mouse_reporting: bool,
}

#[cfg(feature = "test-support")]
struct RecordScrollEvidenceInput<'a> {
    ui: &'a egui::Ui,
    sid: &'a String,
    backend: &'a TerminalBackend,
    focused: bool,
}

impl Viewer<'_> {
    /// Hit-test the pointer against the terminal's link targets. None when
    /// the backend is gone.
    pub(super) fn terminal_hover_target(
        &self,
        ui: &egui::Ui,
        frame: &TerminalFrame<'_>,
    ) -> Option<HoverTarget> {
        let session = frame.session;
        let sid = &session.id;
        let response = &frame.response;
        let dragging = ui.input(|i| i.pointer.any_down());
        let backend = self.app.backends.get(sid)?;
        #[cfg(feature = "test-support")]
        Self::record_scroll_evidence(RecordScrollEvidenceInput {
            ui,
            sid,
            backend,
            focused: frame.focused,
        });
        let target = if !frame.input_enabled || dragging || self.app.hover_popup.is_some() {
            None
        } else {
            response.hover_pos().and_then(|pos| {
                backend.target_at(pos.x - response.rect.left(), pos.y - response.rect.top())
            })
        };
        let token = target.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        let key = format!("target:{}:{}:{}", sid, session.cwd.display(), token);
        let mouse_reporting = backend
            .last_content()
            .terminal_mode
            .intersects(egui_term::TerminalMode::MOUSE_MODE);
        Some(HoverTarget {
            target,
            token,
            key,
            mouse_reporting,
        })
    }

    #[cfg(feature = "test-support")]
    fn record_scroll_evidence(input: RecordScrollEvidenceInput<'_>) {
        let RecordScrollEvidenceInput {
            ui,
            sid,
            backend,
            focused,
        } = input;
        if std::env::var_os("TERMINATOR_CAPTURE_PATH").is_none() {
            return;
        }
        let content = backend.last_content();
        let snapshot = (
            focused,
            content.display_offset,
            content.terminal_mode.bits(),
        );
        let key = egui::Id::unique(("scroll-evidence", sid));
        if ui.ctx().data(|d| d.get_temp::<(bool, usize, u32)>(key)) != Some(snapshot) {
            crate::console::Console::err(format_args!(
                "Scroll evidence: session={sid} focused={} offset={} modes={}",
                snapshot.0, snapshot.1, snapshot.2
            ));
            ui.ctx().data_mut(|d| d.insert_temp(key, snapshot));
        }
    }

    /// Resolve the hovered token to a file in the background, once.
    pub(super) fn request_hover_target(&mut self, frame: &TerminalFrame<'_>, hover: &HoverTarget) {
        let HoverTarget { token, key, .. } = hover;
        if !token.is_empty()
            && !self.app.targets.contains_key(key)
            && self.app.loading.insert(key.clone())
        {
            let _ = self.app.jobs.send(Job::ResolveTarget(
                key.clone(),
                token.clone(),
                frame.session.cwd.clone(),
            ));
        }
    }

    /// Whether the user asked for the target's file menu, now or while the
    /// target was still resolving. Typing, Esc, a pointer press or a lost
    /// window focus drops a request that still waits.
    fn file_menu_requested(
        &self,
        ui: &egui::Ui,
        frame: &TerminalFrame<'_>,
        hover: &HoverTarget,
    ) -> bool {
        let response = &frame.response;
        let pending = response.id.with("pending-file-menu");
        // Keep plain clicks in mouse mode limited to resolved web links.
        let web_only = hover.mouse_reporting && !ui.input(|i| i.modifiers.command);
        let activate = response.clicked() || (!hover.mouse_reporting && frame.modifier_pressed);
        let cancelled = link_menu_cancelled(ui.ctx()) || ui.input(|i| i.pointer.any_down());
        let previous = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<(String, bool)>(pending));
        let web_only = if activate {
            web_only
        } else if let Some((_, web_only)) = previous.filter(|(key, _)| key == &hover.key) {
            web_only
        } else {
            return false;
        };
        let requested = !cancelled
            && hover.target.is_some()
            && self.app.hover_popup.is_none()
            && !self.app.text_input_focused(ui.ctx());
        if requested && self.app.loading.contains(&hover.key) {
            ui.ctx()
                .data_mut(|data| data.insert_temp(pending, (hover.key.clone(), web_only)));
        }
        requested
            && (!web_only
                || matches!(
                    self.app.targets.get(&hover.key),
                    Some(Some(services::Target::Url(_)))
                ))
    }

    /// A Cmd/Ctrl click in a mouse-mode app on a link that is no file or web
    /// page (`mailto:`, or a URL inside a longer token): open it in the
    /// system's app, because the widget leaves that click to us.
    fn open_unresolved_link(&mut self, frame: &TerminalFrame<'_>) {
        let response = &frame.response;
        let Some(pos) = response.hover_pos() else {
            return;
        };
        let url = self
            .app
            .backends
            .get_mut(&frame.session.id)
            .and_then(|backend| {
                backend.url_at(pos.x - response.rect.left(), pos.y - response.rect.top())
            });
        if let Some(url) = url {
            let _ = self.app.jobs.send(Job::Browser(url));
        }
    }

    /// Underline a resolved hover target, remember it for copy, and open
    /// its file menu on click or the link modifier.
    pub(super) fn show_resolved_target(
        &mut self,
        ui: &mut egui::Ui,
        frame: &TerminalFrame<'_>,
        hover: &HoverTarget,
    ) {
        let sid = &frame.session.id;
        let response = &frame.response;
        let requested = self.file_menu_requested(ui, frame, hover);
        let resolved = self.app.targets.get(&hover.key).cloned();
        if requested && hover.mouse_reporting && matches!(resolved, Some(None)) {
            self.open_unresolved_link(frame);
        }
        let (Some(target), Some(resolved)) = (&hover.target, &resolved.flatten()) else {
            return;
        };
        if ui.input(|i| i.pointer.any_down()) {
            return;
        }
        self.app
            .remember_hover_copy(crate::workspace_ui::hover::RememberHoverCopyInput {
                ui,
                sid,
                target: resolved,
                rects: target
                    .rects
                    .iter()
                    .map(|rect| rect.translate(response.rect.min.to_vec2()))
                    .collect(),
                strip: self.strip,
            });
        for rect in &target.rects {
            let rect = rect.translate(response.rect.min.to_vec2());
            ui.painter().with_clip_rect(response.rect).line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                egui::Stroke::new(1.0, appearance::color(&self.app.theme.accent)),
            );
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        // An OSC 8 link shows other text than its target: show the URI.
        if target.hyperlink && self.app.hover_popup.is_none() {
            let _ = response
                .clone()
                .on_hover_text_at_pointer(resolved.display());
        }
        if requested {
            let rect = target
                .rects
                .first()
                .copied()
                .unwrap_or(egui::Rect::ZERO)
                .translate(response.rect.min.to_vec2());
            self.app.hover_popup = Some(HoverPopup {
                session: sid.clone(),
                key: hover.key.clone(),
                target: resolved.clone(),
                rect,
            });
            #[cfg(feature = "test-support")]
            crate::console::Console::err(format_args!(
                "Terminal file menu opened: {}",
                resolved.display()
            ));
        }
    }

    /// A right click resolves the selection (or the hovered token) for the
    /// context menu's file actions.
    pub(super) fn terminal_secondary_click(
        &mut self,
        ui: &egui::Ui,
        frame: &TerminalFrame<'_>,
        token: &str,
    ) {
        if !frame.response.secondary_clicked() {
            return;
        }
        let session = frame.session;
        let sid = &session.id;
        let selected = self
            .app
            .backends
            .get(sid)
            .map_or_else(String::new, TerminalBackend::selectable_content);
        let text = if selected.trim().is_empty() {
            token.to_owned()
        } else {
            selected
        };
        let key = format!("target:{}:{}:{}", sid, session.cwd.display(), text);
        ui.ctx()
            .data_mut(|d| d.insert_temp(frame.menu_key, key.clone()));
        if !self.app.targets.contains_key(&key) && self.app.loading.insert(key.clone()) {
            let _ = self
                .app
                .jobs
                .send(Job::ResolveTarget(key, text, session.cwd.clone()));
        }
    }
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod target_tests;
