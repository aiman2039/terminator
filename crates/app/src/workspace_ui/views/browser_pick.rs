//! Design mode (Pick element) for Browser tabs: start and stop the one-shot
//! picker, poll its result, and the bar that offers Copy and Paste to agent.
//! The result is page text: it reaches an agent only on an explicit click,
//! through the Ask agent paste path, never with Enter.
use super::super::super::*;
use crate::browser::extras::PickState;
use crate::browser::pick::{self, Poll};

impl App {
    pub(crate) fn browser_picking(&self, key: &str) -> bool {
        matches!(
            self.browser_extras.pick.get(key),
            Some(PickState::Picking { .. })
        )
    }

    /// Toolbar button and Find Action: start picking, or stop when on.
    pub(crate) fn toggle_browser_pick(&mut self, key: &str) {
        if self.browser_picking(key) {
            self.cancel_browser_pick(key);
            return;
        }
        let token = pick::new_token();
        if !self.browser_host.start_pick(key, &token) {
            self.info = Some("Pick element needs the page to show in the embedded browser.".into());
            return;
        }
        self.browser_extras.pick.insert(
            key.to_owned(),
            PickState::Picking {
                token,
                polled: Instant::now(),
            },
        );
    }

    /// Stops a running picker in the page; a picked result stays.
    pub(crate) fn cancel_browser_pick(&mut self, key: &str) {
        if let Some(PickState::Picking { token, .. }) = self.browser_extras.pick.get(key) {
            self.browser_host.cancel_pick(key, token);
            self.browser_extras.pick.remove(key);
        }
    }

    /// Reads the page's answer every [`pick::POLL_EVERY`] while picking.
    fn poll_browser_pick(&mut self, ctx: &egui::Context, key: &str, url: &str) {
        let Some(PickState::Picking { token, polled }) = self.browser_extras.pick.get_mut(key)
        else {
            return;
        };
        if let Some(answer) = self.browser_host.take_pick(key) {
            match pick::parse_poll(&answer, url) {
                Poll::Pending => {}
                Poll::Picked(picked) => {
                    self.browser_extras
                        .pick
                        .insert(key.to_owned(), PickState::Ready(picked));
                    return;
                }
                Poll::Gone | Poll::Cancelled => {
                    self.browser_extras.pick.remove(key);
                    return;
                }
                Poll::Invalid => {
                    let token = token.clone();
                    self.browser_host.cancel_pick(key, &token);
                    self.browser_extras.pick.remove(key);
                    self.info = Some("The page sent no usable element.".into());
                    return;
                }
            }
        }
        if polled.elapsed() >= pick::POLL_EVERY {
            *polled = Instant::now();
            self.browser_host.poll_pick(key, token);
        }
        ctx.request_repaint_after(pick::POLL_EVERY);
    }

    /// The bar under the toolbar while picking or after a pick.
    pub(super) fn browser_pick_bar(&mut self, ui: &mut egui::Ui, key: &str, url: &str) {
        self.poll_browser_pick(ui.ctx(), key, url);
        match self.browser_extras.pick.get(key) {
            Some(PickState::Picking { .. }) => {
                let mut cancel = false;
                ui.horizontal(|ui| {
                    ui.label("Click an element in the page. Esc cancels.");
                    cancel = ui.button("Cancel").clicked();
                });
                if cancel {
                    self.cancel_browser_pick(key);
                }
            }
            Some(PickState::Ready(picked)) => {
                let picked = picked.clone();
                self.picked_bar(ui, key, &picked);
            }
            None => {}
        }
    }

    fn picked_bar(&mut self, ui: &mut egui::Ui, key: &str, picked: &pick::Picked) {
        let targets = self.ask_targets();
        let mut copy = false;
        let mut paste = None;
        let mut close = false;
        ui.horizontal(|ui| {
            close = appearance::sidebar_action(ui, "X", "Close").clicked();
            copy = ui.button("Copy").clicked();
            let none = targets.is_empty().then_some("No open agent terminal");
            ui.add_enabled_ui(none.is_none(), |ui| {
                let menu = appearance::menu_button(ui, "Paste to agent", |ui| {
                    for (id, label) in &targets {
                        if ui.button(label).clicked() {
                            paste = Some(id.clone());
                            ui.close();
                        }
                    }
                });
                if let Some(why) = none {
                    let _ = menu.response.on_disabled_hover_text(why);
                }
            });
            ui.add(
                egui::Label::new(format!("Picked <{}>  {}", picked.tag, picked.selector))
                    .truncate(),
            );
        });
        if copy {
            self.copy_with_note(ui.ctx(), pick::markdown(picked), "Element");
        }
        if let Some(session) = paste {
            self.paste_picked(&session, picked);
        }
        if close {
            self.browser_extras.pick.remove(key);
        }
    }

    /// Types the picked element into `session` without Enter.
    fn paste_picked(&mut self, session: &str, picked: &pick::Picked) {
        let bracketed = self.backends.get(session).is_some_and(|backend| {
            backend
                .last_content()
                .terminal_mode
                .contains(egui_term::TerminalMode::BRACKETED_PASTE)
        });
        let text = crate::composer::paste_text(&pick::markdown(picked), bracketed);
        self.paste_prompt(session, &text, pick::PASTE_ENTER);
    }
}
