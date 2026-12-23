mod live;

use super::attention::{
    AttentionAction, AttentionCard, NoticeGroup, TerminalCard, activity_label,
    attention_badge_label, attention_card_in, join_labels, state_color, terminal_card,
};
use super::explorer_rows::{
    PaintHeaderCountInput, cached_variable_card, paint_header_count, skip_clipped_row,
};
#[cfg(feature = "test-support")]
use crate::diagnostics;
use crate::{
    App, appearance,
    preferences::{AgentStateFilter, AgentsTab, SidebarTool},
    settings_ui::SettingsSection,
};
use eframe::egui::{self};
use terminator_core::{Session, TERMINAL_NOTICES_CAPABILITY, now};

/// How one notice group card is drawn.
struct NoticeCardInput<'a> {
    session: Option<&'a Session>,
    highlight: bool,
}

impl App {
    /// Expanded playback controls stay at the top of the project sidebar.
    /// The Player and Agents icons live in the project header.
    pub(crate) fn agent_bar(&mut self, ui: &mut egui::Ui) {
        if !self.player_chrome_expanded() {
            return;
        }
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 4.0;
        self.player_live_controls(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(egui::Separator::default().spacing(4.0));
        ui.spacing_mut().item_spacing.y = spacing;
    }

    pub(crate) fn agent_bar_badge(&self) -> String {
        let (waiting, unread) = self.attention_counts();
        attention_badge_label(waiting, unread)
    }

    pub(crate) fn note_agent_bar_badge(&self, ui: &egui::Ui) {
        let badge = self.agent_bar_badge();
        #[cfg(feature = "test-support")]
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::unique("agent-bar-badge"), badge);
        });
        #[cfg(not(feature = "test-support"))]
        let _ = (ui, badge);
    }

    /// The left sidebar is visible and paints the Agents inbox.
    pub(crate) fn left_agents_shown(&self) -> bool {
        self.preferences.left_shows(SidebarTool::Agents)
    }

    pub(crate) fn toggle_left_agents(&mut self) {
        if self.left_agents_shown() {
            self.preferences
                .set_left_content(crate::LeftContent::Projects);
            return;
        }
        self.show_left_agents();
    }

    /// Agents in the left sidebar. Coming from other content starts on
    /// Needs attention; reopening a hidden Agents sidebar keeps its view.
    pub(crate) fn show_left_agents(&mut self) {
        if self.preferences.left_content() != crate::LeftContent::Agents {
            self.preferences.agents_tab = AgentsTab::NeedsAttention;
        }
        self.preferences
            .set_left_content(crate::LeftContent::Agents);
        self.preferences.left_visible = true;
    }

    /// Header bell in the right header tools. Same square as the other header
    /// controls, with a corner count.
    pub(crate) fn header_agents_button(&mut self, ui: &mut egui::Ui) {
        let (waiting, unread) = self.attention_counts();
        let summary = self.agents_summary();
        let tip = if summary.is_empty() {
            "Pending agent notifications. Click to switch between Agents and Projects.".to_string()
        } else {
            format!("{summary}. Click to switch between Agents and Projects.")
        };
        let response = appearance::framed_icon_button(appearance::FramedIconButtonInput {
            ui,
            icon: "Bell",
            tip: &tip,
            selected: self.left_agents_shown(),
            tint: appearance::icon_color(),
        });
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Agents"));
        // At most one of the two is not zero.
        let count = waiting.max(unread);
        if count > 0 {
            paint_header_count(PaintHeaderCountInput {
                ui,
                rect: response.rect,
                count,
                color: appearance::color(if waiting > 0 {
                    &self.theme.status_waiting
                } else {
                    &self.theme.text
                }),
            });
        }
        #[cfg(feature = "test-support")]
        diagnostics::record(ui.ctx(), "left-agent-bar", response.rect);
        if response.clicked() {
            self.toggle_left_agents();
        }
    }

    pub(crate) fn header_agents_menu(&mut self, ui: &mut egui::Ui) -> bool {
        let summary = self.agents_summary();
        let label = if summary.is_empty() {
            "Agents".to_string()
        } else {
            format!("Agents · {summary}")
        };
        let mark = if self.left_agents_shown() { "✓" } else { "" };
        let clicked = appearance::menu_item(appearance::MenuItemInput {
            ui,
            label: &label,
            icon: "Bell",
            shortcut: mark,
        })
        .clicked();
        if clicked {
            self.toggle_left_agents();
        }
        clicked
    }

    /// The inbox is on screen in either sidebar.
    pub(crate) fn agents_inbox_open(&self) -> bool {
        self.left_agents_shown()
            || (self.preferences.visible
                && !self.preferences.right_projects
                && self.preferences.tool == SidebarTool::Agents)
    }

    /// The existing inbox: pending notifications plus terminal notices.
    pub(super) fn agents_needs_attention(&mut self, ui: &mut egui::Ui) {
        let index = self.sidebar_index();
        let all_notices = self.pinned_first(&index.pending_groups, |group| {
            group.notices.first().map(|n| n.session_id.as_str())
        });
        let all_terminal = &index.terminal_pending;
        self.triage_undo_bar(ui);
        if !all_notices.is_empty()
            || !all_terminal.is_empty()
            || self.triage.filter != super::attention::InboxFilter::All
        {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for filter in super::attention::InboxFilter::ALL {
                    let selected = self.triage.filter == filter;
                    if ui.selectable_label(selected, filter.label()).clicked() {
                        self.triage.filter = filter;
                    }
                }
            });
            ui.add_space(2.0);
        }
        let filter = self.triage.filter;
        let notices: Vec<_> = all_notices
            .into_iter()
            .filter(|group| {
                group
                    .notices
                    .first()
                    .is_some_and(|n| filter.matches_event(n.state))
            })
            .collect();
        let show_terminal = matches!(
            filter,
            super::attention::InboxFilter::All
                | super::attention::InboxFilter::Problems
                | super::attention::InboxFilter::Updates
        );
        let terminal_notices = if show_terminal {
            all_terminal.as_slice()
        } else {
            &[]
        };
        appearance::sidebar_scroll("agents").show(ui, |ui| {
            if notices.is_empty() && terminal_notices.is_empty() {
                if filter == super::attention::InboxFilter::All {
                    self.agents_empty(ui);
                } else {
                    ui.weak(format!("No {} items", filter.label().to_lowercase()));
                }
            }
            for group in notices {
                let Some(notice) = group.notices.first() else {
                    continue;
                };
                let highlight = group
                    .notices
                    .iter()
                    .any(|n| self.detail.as_ref() == Some(&n.id));
                self.notice_group_card(
                    ui,
                    group,
                    NoticeCardInput {
                        session: index
                            .sessions
                            .get(&notice.session_id)
                            .map(std::convert::AsRef::as_ref),
                        highlight,
                    },
                );
            }
            for notice in terminal_notices {
                let Some(layout_key) = index.terminal_layout_keys.get(&notice.id).copied() else {
                    continue;
                };
                self.terminal_notice_card(ui, notice, layout_key);
            }
        });
    }

    /// One notice group as an attention card; applies the card's action.
    fn notice_group_card(
        &mut self,
        ui: &mut egui::Ui,
        group: &NoticeGroup,
        input: NoticeCardInput<'_>,
    ) {
        let NoticeCardInput { session, highlight } = input;
        let Some(notice) = group.notices.first() else {
            return;
        };
        let selected = self.active_session.as_ref() == Some(&notice.session_id);
        let presented = self.present_session(&notice.session_id);
        let history = self.notice_history_brand(notice);
        let usage = self.agent_usage_chips(&notice.session_id);
        let brand_icon = history
            .as_ref()
            .map(|(icon, _)| *icon)
            .or(presented.brand_icon);
        let history_label = history.map(|(_, label)| label);
        let brand_label = history_label
            .as_deref()
            .or(presented.brand_label.as_deref());
        let project = session.and_then(|session| {
            self.state
                .projects
                .iter()
                .find(|project| project.id == session.project_id)
                .map(|project| project.name.as_str())
        });
        let action = attention_card_in(
            ui,
            AttentionCard {
                theme: &self.theme,
                notice,
                session,
                selected,
                highlight,
                brand_icon,
                brand_label,
                pinned: self.session_pinned(&notice.session_id),
                triage: self.triage_available(),
                usage: &usage,
                group_extra: group.notices.get(1..).unwrap_or(&[]),
            },
            project,
        );
        self.apply_group_action(group, action);
    }

    /// A terminal notice as an attention card: Go to terminal (also a click
    /// on the card) and Dismiss. Display only; no lifecycle effect.
    fn terminal_notice_card(
        &mut self,
        ui: &mut egui::Ui,
        notice: &terminator_core::TerminalNotice,
        layout_key: u64,
    ) {
        let index = self.sidebar_index();
        let session = index
            .sessions
            .get(&notice.session_id)
            .map(std::convert::AsRef::as_ref);
        let project = session.and_then(|session| {
            self.state
                .projects
                .iter()
                .find(|project| project.id == session.project_id)
                .map(|project| project.name.as_str())
        });
        let input = TerminalCard {
            theme: &self.theme,
            notice,
            session,
            project,
            selected: self.active_session.as_ref() == Some(&notice.session_id),
            dismiss: self
                .state
                .capabilities
                .iter()
                .any(|c| c == TERMINAL_NOTICES_CAPABILITY),
        };
        let mut action = AttentionAction::None;
        cached_variable_card(ui, layout_key, |ui| {
            let (picked, rect) = terminal_card(ui, &input);
            action = picked;
            rect
        });
        match action {
            AttentionAction::Go => {
                self.go_session(&notice.session_id);
                if self.active_session.as_ref() == Some(&notice.session_id) {
                    self.dismiss_terminal_reports(&notice.session_id, Some(notice));
                }
            }
            AttentionAction::Dismiss => {
                self.dismiss_terminal_reports(&notice.session_id, Some(notice))
            }
            _ => {}
        }
    }

    /// Marks every unread notice read with the per-card Mark read request.
    /// Read state only: nothing is resolved or dismissed.
    pub(crate) fn mark_all_read(&mut self) {
        let ids: Vec<String> = self
            .cached_unread_groups()
            .iter()
            .flat_map(|group| group.notices.iter())
            .filter(|notice| !notice.read)
            .map(|notice| notice.id.clone())
            .collect();
        for id in ids {
            self.apply_notice_action(id, crate::sidebar_ui::AttentionAction::Read);
        }
        self.unread_selected = None;
    }

    /// Read-state inbox. Marking read never resolves, dismisses, or changes
    /// lifecycle; the selected row stays until selection or filter changes.
    pub(super) fn agents_unread(&mut self, ui: &mut egui::Ui) {
        let index = self.sidebar_index();
        let notices = self.cached_unread_groups();
        if !notices.is_empty() {
            let response = appearance::icon_label_button(appearance::IconLabelButtonInput {
                ui,
                icon: "CircleCheck",
                label: "Mark all read",
                height: appearance::TOOLBAR_BUTTON,
            })
            .on_hover_text("Mark every unread event read (keeps agent state)");
            #[cfg(feature = "test-support")]
            diagnostics::record(ui.ctx(), "agents-mark-all-read", response.rect);
            if response.clicked() {
                self.mark_all_read();
            }
        }
        appearance::sidebar_scroll("agents-unread").show(ui, |ui| {
            if notices.is_empty() {
                ui.weak("No unread agent events");
                return;
            }
            let ordered = self.pinned_first(&notices, |group| {
                group.notices.first().map(|n| n.session_id.as_str())
            });
            for group in ordered {
                let Some(notice) = group.notices.first() else {
                    continue;
                };
                let highlight = group.notices.iter().any(|n| {
                    self.detail.as_ref() == Some(&n.id)
                        || self.unread_selected.as_deref() == Some(n.id.as_str())
                });
                self.notice_group_card(
                    ui,
                    group,
                    NoticeCardInput {
                        session: index
                            .sessions
                            .get(&notice.session_id)
                            .map(std::convert::AsRef::as_ref),
                        highlight,
                    },
                );
            }
        });
    }

    fn agents_empty(&mut self, ui: &mut egui::Ui) {
        if self.hook_status.is_empty() {
            ui.weak("Checking agent hooks…");
            return;
        }
        if self.state.agents.is_empty() && !self.hook_status.values().any(|installed| *installed) {
            ui.weak("Agent hooks are not configured");
            if ui.small_button("Set up hooks").clicked() {
                self.open_settings();
                self.settings_section = SettingsSection::AgentHooks;
            }
            return;
        }
        ui.weak("No pending agent events");
    }

    #[cfg(any(test, target_os = "macos", target_os = "linux"))]
    pub(crate) fn waiting_notice_count(&self) -> usize {
        self.sidebar_index().waiting_count
    }

    /// Single source for the `(waiting, unread)` count of the header bell,
    /// the summaries, the status bar and the stripe dot. One count shows:
    /// the waiting agents, or with none waiting the unread sessions.
    pub(crate) fn attention_counts(&self) -> (usize, usize) {
        let index = self.sidebar_index();
        match index.waiting_count {
            0 => (0, index.unread_count),
            waiting => (waiting, 0),
        }
    }

    /// Live agents that work and live agents that are done, from hooks.
    pub(crate) fn activity_counts(&self) -> (usize, usize) {
        let index = self.sidebar_index();
        (index.working_count, index.done_count)
    }

    /// "1 waiting · 2 working · 1 done": attention first, then activity.
    pub(crate) fn agents_summary(&self) -> String {
        let (waiting, unread) = self.attention_counts();
        let (working, done) = self.activity_counts();
        join_labels(
            &attention_badge_label(waiting, unread),
            &activity_label(working, done),
        )
    }
}
