//! Painting a remote window tab and turning egui input into bridge input.
//! One app pixel is one point: most X11 apps do not scale themselves, so
//! 1:1 with physical pixels would make them tiny on HiDPI screens. The
//! tab's size in points is the size the app is asked to take.

use super::pointer::{Geometry, pointer_messages};
use super::*;
use eframe::egui::{Event, EventFilter, Modifiers, Pos2, Rect, Sense, TextureOptions};

/// A size must hold this long before it is sent, so a drag sends one resize.
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(200);
/// App pixels per egui point (see the module docs).
const APP_PIXELS_PER_POINT: f32 = 1.0;

#[derive(Default)]
pub(crate) struct WindowView {
    texture: Option<egui::TextureHandle>,
    /// Size and focus of the last configure sent.
    sent: Option<(u32, u32, bool)>,
    /// A wanted configure, and since when.
    wanted: Option<((u32, u32, bool), Instant)>,
    held: Modifiers,
    keys_down: Vec<u32>,
    focused: bool,
    /// The pointer was over the window in the last paint.
    hovered: bool,
    /// The egui pass that last painted this window as a tab. Only the first
    /// view in a pass sends input, so two views of one window do not fight.
    painted_pass: Option<u64>,
    /// When the user last asked the app to close the window.
    pub(super) close_asked: Option<Instant>,
}

impl WindowView {
    /// Applies new pixels. `false` when they are patches for a texture this
    /// view does not have (or of another size): read the whole window.
    pub(super) fn set_pixels(
        &mut self,
        ctx: &egui::Context,
        name: impl FnOnce() -> String,
        pixels: Pixels,
    ) -> bool {
        match (pixels, &mut self.texture) {
            (Pixels::Full(image), Some(texture)) => texture.set(image, TextureOptions::NEAREST),
            (Pixels::Full(image), None) => {
                self.texture = Some(ctx.load_texture(name(), image, TextureOptions::NEAREST));
            }
            (Pixels::Patches(patches), Some(texture)) => {
                let [width, height] = texture.resolution();
                let fits = patches.iter().all(|([x, y], image)| {
                    x.saturating_add(image.width()) <= width
                        && y.saturating_add(image.height()) <= height
                });
                if !fits {
                    return false;
                }
                for (pos, image) in patches {
                    texture.set_partial(pos, image, TextureOptions::NEAREST);
                }
            }
            (Pixels::Patches(_), None) => return false,
        }
        true
    }

    pub(super) fn has_focus(&self) -> bool {
        self.focused
    }

    /// When no tab painted this window in this pass or the one before:
    /// releases held keys, tells the app it lost focus and the pointer,
    /// once. The previous pass counts because floating panes paint after
    /// this check runs.
    pub(super) fn release_if_unpainted(&mut self, window: u64, pass: u64) -> Vec<ClientMessage> {
        let mut out = Vec::new();
        if self
            .painted_pass
            .is_some_and(|p| p >= pass.saturating_sub(1))
        {
            return out;
        }
        key_messages(self, (window, false), (&[], Modifiers::NONE), &mut out);
        if let Some((width, height, true)) = self.sent
            && let Some(unfocused) = self.configure_due((width, height, false), Instant::now())
        {
            out.push(configure(window, unfocused));
        }
        if std::mem::take(&mut self.hovered) {
            out.push(ClientMessage::PointerLeave {
                id: WindowId(window),
            });
        }
        out
    }

    /// The configure to send now, if the wanted one held long enough.
    fn configure_due(
        &mut self,
        wanted: (u32, u32, bool),
        now: Instant,
    ) -> Option<(u32, u32, bool)> {
        if self.sent == Some(wanted) {
            self.wanted = None;
            return None;
        }
        let since = match self.wanted {
            Some((w, since)) if w == wanted => since,
            _ => {
                self.wanted = Some((wanted, now));
                now
            }
        };
        // Focus changes go at once; sizes wait for the drag to settle.
        let only_focus = self
            .sent
            .is_some_and(|s| (s.0, s.1) == (wanted.0, wanted.1));
        if only_focus || now.duration_since(since) >= RESIZE_DEBOUNCE {
            self.sent = Some(wanted);
            self.wanted = None;
            return Some(wanted);
        }
        None
    }
}

fn configure(window: u64, (width, height, focused): (u32, u32, bool)) -> ClientMessage {
    ClientMessage::Configure {
        id: WindowId(window),
        width,
        height,
        scale: 1,
        focused,
    }
}

/// The egui ID of a remote window's pane; it has keyboard focus while the
/// window takes keys.
pub(super) fn pane_id(project: &str, window: u64) -> egui::Id {
    egui::Id::unique(("remote-app", project, window))
}

impl App {
    pub(crate) fn remote_app_view(&mut self, ui: &mut egui::Ui, project: &str, window: u64) {
        let session = self.remote_apps.sessions.get(project);
        let state = session.and_then(|s| s.state.clone());
        let error = session.and_then(|s| s.error.clone());
        let session_id = session.and_then(|s| s.id.clone());
        let key = (project.to_owned(), window);
        let shown = state
            .as_ref()
            .is_some_and(|s| s.windows.iter().any(|w| w.id.0 == window))
            && self
                .remote_apps
                .windows
                .get(&key)
                .is_some_and(|v| v.texture.is_some());
        let (Some(state), true, Some(session_id)) = (state.as_deref(), shown, session_id) else {
            self.remote_app_placeholder(ui, project, (state.as_deref(), error));
            return;
        };
        let rect = ui.available_rect_before_wrap();
        let id = pane_id(project, window);
        let response = ui.interact(rect, id, Sense::click_and_drag());
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        let geometry = Geometry::new(state, window, (rect.min, APP_PIXELS_PER_POINT));
        self.paint_remote_windows(ui, project, (&geometry, &response));
        let pass = ui.ctx().cumulative_pass_nr();
        // `shown` checked the view has a texture, so it exists.
        let Some(view) = self.remote_apps.windows.get_mut(&key) else {
            return;
        };
        if view.painted_pass == Some(pass) {
            // Another view of this window already sent input this pass.
            return;
        }
        view.painted_pass = Some(pass);
        if response.clicked() || response.drag_started() {
            response.request_focus();
            self.focus_non_terminal();
        }
        self.remote_view_input(ui, (&key, session_id), (&geometry, &response));
    }

    fn paint_remote_windows(
        &self,
        ui: &egui::Ui,
        project: &str,
        (geometry, response): (&Geometry, &egui::Response),
    ) {
        let painter = ui.painter_at(response.rect);
        for place in &geometry.placed {
            if let Some(texture) = self
                .remote_apps
                .windows
                .get(&(project.to_owned(), place.id))
                .and_then(|v| v.texture.as_ref())
            {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                painter.image(texture.id(), place.rect, uv, egui::Color32::WHITE);
            }
        }
        if let Some(pos) = response.hover_pos()
            && let Some(cursor) = self.remote_apps.cursors.get(project)
        {
            cursor.show(ui, pos, geometry.ppp);
        }
    }

    /// Sends this pass's configure, pointer and key input of a painted
    /// window.
    fn remote_view_input(
        &mut self,
        ui: &egui::Ui,
        (key, session_id): (&(String, u64), String),
        (geometry, response): (&Geometry, &egui::Response),
    ) {
        let window = key.1;
        let rect = response.rect;
        let focused = response.has_focus() && ui.ctx().input(|i| i.focused);
        let size = (
            physical(rect.width(), geometry.ppp),
            physical(rect.height(), geometry.ppp),
            focused,
        );
        let mut messages = Vec::new();
        let Some(view) = self.remote_apps.windows.get_mut(key) else {
            return;
        };
        let hovered = response.hovered() || response.is_pointer_button_down_on();
        if std::mem::replace(&mut view.hovered, hovered)
            && !hovered
            && let Some(first) = geometry.placed.first()
        {
            messages.push(ClientMessage::PointerLeave {
                id: WindowId(first.id),
            });
        }
        if let Some(due) = view.configure_due(size, Instant::now()) {
            messages.push(configure(window, due));
        } else if view.wanted.is_some() {
            ui.ctx().request_repaint_after(RESIZE_DEBOUNCE);
        }
        let events = ui.input(|i| i.events.clone());
        let modifiers = ui.input(|i| i.modifiers);
        pointer_messages(&events, geometry, response, &mut messages);
        let paste = key_messages(view, (window, focused), (&events, modifiers), &mut messages);
        match paste {
            // One request keeps the order: clipboard first, then the keys.
            Some(text) if text.len() <= terminator_core::remote_apps::MAX_CLIPBOARD => {
                messages.truncate(terminator_core::remote_apps::MAX_INPUT);
                self.send(terminator_core::Request::RemoteAppsClipboard {
                    session: session_id,
                    text,
                    then: messages,
                });
            }
            _ if !messages.is_empty() => self.send_remote_input(session_id, messages),
            _ => {}
        }
    }

    fn remote_app_placeholder(
        &mut self,
        ui: &mut egui::Ui,
        project: &str,
        (state, error): (Option<&RemoteAppsState>, Option<String>),
    ) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            let status = state.map(|s| s.status);
            let text = match status {
                None | Some(RemoteAppsStatus::Connecting) => match state {
                    Some(s) if s.retry_in_seconds > 0 => {
                        format!("Reconnecting in {} s…", s.retry_in_seconds)
                    }
                    _ => "Connecting to the remote app…".to_owned(),
                },
                Some(RemoteAppsStatus::Connected) => "The window is closed on the host.".to_owned(),
                Some(RemoteAppsStatus::Failed)
                    if state.and_then(|s| s.error_kind) == Some(ErrorKind::TakenOver) =>
                {
                    "Another Terminator shows these remote apps now.".to_owned()
                }
                Some(RemoteAppsStatus::Failed) => "Remote apps stopped.".to_owned(),
                Some(RemoteAppsStatus::Disconnected) => "Remote apps are disconnected.".to_owned(),
            };
            ui.label(text);
            if let Some(error) = error.or_else(|| state.and_then(|s| s.error.clone())) {
                ui.label(egui::RichText::new(error).weak());
            }
            if matches!(
                status,
                Some(RemoteAppsStatus::Failed | RemoteAppsStatus::Disconnected)
            ) && ui.button("Connect").clicked()
            {
                self.connect_remote_apps(project);
            }
        });
    }
}

fn physical(points: f32, ppp: f32) -> u32 {
    let pixels = (points * ppp).round();
    if pixels.is_finite() && pixels >= 1.0 {
        // In range: checked above, and tabs are far below u32::MAX pixels.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "Finite, positive and small; checked above."
        )]
        let pixels = pixels.min(16_384.0) as u32;
        pixels
    } else {
        1
    }
}

/// Keys while the tab has focus; on focus loss, releases what is held so
/// the app does not see a stuck key. Returns the text of a paste, which
/// must reach the app's clipboard before the paste key.
fn key_messages(
    view: &mut WindowView,
    (window, focused): (u64, bool),
    (events, modifiers): (&[Event], Modifiers),
    out: &mut Vec<ClientMessage>,
) -> Option<String> {
    let id = WindowId(window);
    let key = |keycode: u32, pressed: bool| ClientMessage::Key {
        id,
        keycode,
        pressed,
    };
    if !focused {
        if view.focused {
            out.extend(view.keys_down.drain(..).map(|code| key(code, false)));
            out.extend(
                keys::modifier_changes(view.held, Modifiers::NONE)
                    .into_iter()
                    .map(|(code, pressed)| key(code, pressed)),
            );
            view.held = Modifiers::NONE;
        }
        view.focused = false;
        return None;
    }
    view.focused = true;
    out.extend(
        keys::modifier_changes(view.held, modifiers)
            .into_iter()
            .map(|(code, pressed)| key(code, pressed)),
    );
    view.held = modifiers;
    let mut paste = None;
    for event in events {
        // egui turns Cmd/Ctrl+C, X and V into these with no key press (the
        // release still comes as a key): press the key for the app.
        let (code, pressed) = match event {
            Event::Copy => (Some(keys::KEY_C), true),
            Event::Cut => (Some(keys::KEY_X), true),
            Event::Paste(text) => {
                paste = Some(text.clone());
                (Some(keys::KEY_V), true)
            }
            Event::Key {
                key: logical,
                physical_key,
                pressed,
                repeat: false,
                ..
            } => (keys::evdev(physical_key.unwrap_or(*logical)), *pressed),
            _ => continue,
        };
        let Some(code) = code else {
            continue;
        };
        if pressed {
            if !view.keys_down.contains(&code) {
                view.keys_down.push(code);
            }
        } else {
            view.keys_down.retain(|c| *c != code);
        }
        out.push(key(code, pressed));
    }
    paste
}
