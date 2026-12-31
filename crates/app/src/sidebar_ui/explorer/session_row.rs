//! Session rows in the project sidebar.
use super::*;

impl App {
    pub(super) fn session_row_for_tab(
        &mut self,
        ui: &mut egui::Ui,
        session: &Session,
        tab: Option<(&str, &str, bool)>,
    ) -> Option<egui::Response> {
        let linked = tab.is_some_and(|(_, _, linked)| linked);
        let rename_tab = tab.map(|(project, id, _)| (project, id));
        self.session_selection.painted(&session.id);
        let presented = self.present_session(&session.id);
        let editing = self.renaming(&session.id, RenameSurface::Sidebar);
        let height = if !editing && presented.notice_preview.is_some() {
            appearance::SESSION_ROW_DETAIL_HEIGHT
        } else {
            appearance::SESSION_ROW_HEIGHT
        };
        if !editing && skip_clipped_row(ui, height) {
            return None;
        }
        let index = self.sidebar_index();
        let response = self.session_row_widget(
            ui,
            SessionRowView {
                linked,
                session,
                presented: &presented,
                editing,
                note: index.terminal_notes.get(&session.id),
            },
        );
        #[cfg(feature = "test-support")]
        diagnostics::record(
            ui.ctx(),
            &format!("session-row:{}", session.id),
            response.rect,
        );
        if editing {
            self.inline_rename(crate::workspace_ui::InlineRenameInput {
                ui,
                sid: &session.id,
                surface: RenameSurface::Sidebar,
                rect: egui::Rect::from_min_max(
                    egui::pos2(response.rect.min.x + 36.0, response.rect.min.y + 4.0),
                    egui::pos2(response.rect.max.x - 6.0, response.rect.max.y - 3.0),
                ),
            });
        }
        if response.clicked() && !editing {
            let modifiers = ui.input(|input| input.modifiers);
            let current = self.active_session.clone();
            if self
                .session_selection
                .click(&session.id, current.as_deref(), modifiers)
            {
                self.go_session(&session.id);
            }
        }
        appearance::context_menu(&response, |ui| {
            self.session_row_menu(ui, session, rename_tab);
        });
        Some(response)
    }

    /// The row itself: status icon, label, trailing state, and hover text.
    fn session_row_widget(&self, ui: &mut egui::Ui, view: SessionRowView<'_>) -> egui::Response {
        let SessionRowView {
            linked,
            session,
            presented,
            editing,
            note,
        } = view;
        let unread_terminal = note.is_some_and(|n| !n.dismissed);
        let current = self.active_session.as_ref() == Some(&session.id);
        let secondary = self.session_row_secondary(session);
        // A live agent row shows its state ("waiting 2m", "working") in the
        // state color; "ended" and "background" still win.
        let agent_state = presented
            .row_state(now())
            .filter(|_| secondary.is_empty() && !editing);
        let color = match (presented.lifecycle, &agent_state) {
            (Some(state), Some(_)) => state_color(state, &self.theme),
            _ => appearance::color(if unread_terminal {
                &self.theme.accent
            } else {
                &self.theme.secondary
            }),
        };
        // The status icon carries agent state; the dot is for terminal notices.
        let trailing = match &agent_state {
            _ if editing => "",
            _ if !secondary.is_empty() => secondary,
            Some(state) => state,
            None if unread_terminal => "●",
            None => "",
        };
        let label = if linked {
            linked_label(&session.label, presented.brand_label.as_deref())
        } else {
            &session.label
        };
        appearance::session_row_spec(
            ui,
            appearance::SessionRowSpec {
                label: if editing { "" } else { label },
                icon: match presented.lifecycle {
                    Some(_) => presented.status_icon,
                    None if session.kind == SessionKind::Editor => "FileCode",
                    None => "Terminal",
                },
                selected: current || self.session_selection.selected(&session.id),
                current,
                trailing,
                tint: color,
                icon_tint: presented
                    .lifecycle
                    .map(|state| state_color(state, &self.theme)),
                spin: presented.spin,
                subtitle: presented.notice_preview.as_deref().filter(|_| !editing),
                brand: presented.brand_icon,
                // The pane header's dot: hook-reported agent state, else
                // the live shell color; never terminal text.
                status_dot: self.terminal_status_color(session),
            },
        )
        .on_hover_ui(|ui| {
            if linked {
                ui.label(&session.label);
            }
            ui.label(format!(
                "{}{}{}",
                presented.diagnostics(now()),
                if secondary.is_empty() {
                    String::new()
                } else {
                    format!("\n{secondary}")
                },
                note.map(|n| format!("\nTerminal: {}\n{}", n.title, n.body))
                    .unwrap_or_default()
            ));
        })
    }

    /// "ended" or "background" for a session not live in its layout.
    fn session_row_secondary(&self, session: &Session) -> &'static str {
        let visible = self
            .layouts
            .get(&session.project_id)
            .is_some_and(|d| d.contains(&Tab::Terminal(session.id.clone())));
        if !session.lifecycle.live() {
            "ended"
        } else if !visible {
            "background"
        } else {
            ""
        }
    }

    fn session_row_menu(
        &mut self,
        ui: &mut egui::Ui,
        session: &Session,
        rename_tab: Option<(&str, &str)>,
    ) {
        if let Some(sids) = self.session_selection.bulk(&session.id) {
            self.session_bulk_menu(ui, &session.project_id, &sids);
            return;
        }
        self.rename_action(ui, &session.id, RenameSurface::Sidebar);
        ui.separator();
        if appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: "Open session",
            icon: "Terminal",
            shortcut: "",
        })
        .clicked()
        {
            self.go_session(&session.id);
            ui.close();
        }
        if session.lifecycle.live() {
            self.open_in_split_items(ui, &session.id);
        }
        if let Some((project_id, tab_id)) = rename_tab
            && appearance::menu_item(appearance::MenuItemInput {
                ui,
                label: "Name tab…",
                icon: "Pencil",
                shortcut: "",
            })
            .clicked()
        {
            self.begin_group_rename(project_id, tab_id, String::new());
            ui.close();
        }
        ui.separator();
        if session.lifecycle.live() {
            if appearance::menu_item(appearance::MenuItemInput {
                ui,
                label: "Close session…",
                icon: "X",
                shortcut: &self.shortcut_label(Action::CloseSession),
            })
            .clicked()
            {
                self.close_session = Some(session.id.clone());
                ui.close();
            }
        } else {
            if let Some(command) = self.resume_command(&session.id)
                && appearance::menu_item(appearance::MenuItemInput {
                    ui,
                    label: "Resume conversation",
                    icon: "Play",
                    shortcut: "",
                })
                .on_hover_text(&command)
                .clicked()
            {
                self.resume_conversation(session, command);
                ui.close();
            }
            self.remove_record_item(ui, &session.id);
        }
    }

    fn open_in_split_items(&mut self, ui: &mut egui::Ui, sid: &str) {
        for (label, icon, split) in [
            (
                "Open in split right",
                "PanelRightClose",
                egui_dock::Split::Right,
            ),
            (
                "Open in split down",
                "PanelBottomClose",
                egui_dock::Split::Below,
            ),
        ] {
            if appearance::menu_item(appearance::MenuItemInput {
                ui,
                label,
                icon,
                shortcut: "",
            })
            .clicked()
            {
                self.open_session_in_split(sid, split);
                ui.close();
            }
        }
    }

    /// Removing a historical record cannot be undone: the first click arms
    /// the row (the menu stays open), the second removes.
    fn remove_record_item(&mut self, ui: &mut egui::Ui, sid: &str) {
        let armed_id = egui::Id::unique(("remove-history-armed", sid));
        let armed = ui
            .data(|data| data.get_temp::<bool>(armed_id))
            .unwrap_or(false);
        let label = if armed {
            "Remove record: click again to confirm"
        } else {
            "Remove historical record…"
        };
        if !appearance::menu_item(appearance::MenuItemInput {
            ui,
            label,
            icon: "X",
            shortcut: "",
        })
        .clicked()
        {
            return;
        }
        if armed {
            ui.data_mut(|data| data.remove::<bool>(armed_id));
            self.send(Request::Remove {
                session: sid.to_owned(),
            });
            self.remove_tab(sid);
            ui.close();
        } else {
            ui.data_mut(|data| data.insert_temp(armed_id, true));
        }
    }
}

/// What one session row shows.
struct SessionRowView<'a> {
    linked: bool,
    session: &'a Session,
    presented: &'a crate::agent_presence::AgentPresentation,
    editing: bool,
    note: Option<&'a terminator_core::TerminalNotice>,
}

fn linked_label<'a>(label: &'a str, brand: Option<&'a str>) -> &'a str {
    if label
        .strip_prefix("Terminal ")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        brand.unwrap_or("Shell")
    } else {
        label
    }
}

#[test]
fn linked_panes_keep_custom_labels() {
    assert_eq!(linked_label("Terminal 4", Some("Codex")), "Codex");
    assert_eq!(linked_label("Terminal 2", None), "Shell");
    assert_eq!(linked_label("logs", Some("Codex")), "logs");
}
