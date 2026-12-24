//! Step rows, racers, and collapsible inline mailbox for the Flows sidebar
//! and Run Page.
use super::Run;
use super::panel::{Act, ROW_HEIGHT};
use super::runs_view::clipped_note;
use super::status;
use crate::*;
use terminator_core::flow::{StepRun, StepStatus};

/// Hover dwell duration before Hover-to-Peek opens the read-only screen peek.
pub(in crate::flows) const PEEK_HOVER_DWELL: Duration = Duration::from_millis(350);

/// Hover-to-Peek dwell state for one view (Flows sidebar or Flow Editor).
#[derive(Clone, Debug)]
pub(in crate::flows) struct PeekHover {
    pub(in crate::flows) session: String,
    pub(in crate::flows) since: Instant,
    pub(in crate::flows) fired: bool,
}

impl PeekHover {
    pub(in crate::flows) fn fired(session: String) -> Self {
        Self {
            session,
            since: Instant::now(),
            fired: true,
        }
    }
}

/// Updates hover-dwell state for a Peek control. Returns `Some(session)` when
/// the pointer has hovered `session` for at least [`PEEK_HOVER_DWELL`],
/// `active_peek` is not already showing that session, and this hover has not
/// already fired (so pressing Esc while hovering does not re-open Peek until
/// the pointer leaves).
pub(in crate::flows) fn poll_peek_hover(
    state: &mut Option<PeekHover>,
    hovered_session: Option<&str>,
    active_peek: Option<&str>,
    now: Instant,
) -> Option<String> {
    let Some(session) = hovered_session else {
        *state = None;
        return None;
    };
    if active_peek == Some(session) {
        if let Some(prev) = state
            && prev.session == session
        {
            prev.fired = true;
        } else {
            *state = Some(PeekHover {
                session: session.to_owned(),
                since: now,
                fired: true,
            });
        }
        return None;
    }
    match state {
        Some(prev) if prev.session == session => {
            if prev.fired {
                None
            } else if now.duration_since(prev.since) >= PEEK_HOVER_DWELL {
                prev.fired = true;
                Some(session.to_owned())
            } else {
                None
            }
        }
        _ => {
            *state = Some(PeekHover {
                session: session.to_owned(),
                since: now,
                fired: false,
            });
            None
        }
    }
}

impl App {
    /// One step: its colored state icon (the loader turns), its ID, what it
    /// waits for and its attempt, and Retry for a failed step of a live
    /// run. A click shows its terminal. Under it, the stall badge.
    pub(super) fn flow_step_row(
        &mut self,
        ui: &mut egui::Ui,
        (run, id, step): (&Run, &String, &StepRun),
        (act, hovered_peek): (&mut Option<Act>, &mut Option<String>),
    ) {
        let style = status::step_style(step);
        let mut state = match step.status {
            StepStatus::Waiting if !step.needs.is_empty() => {
                format!("after {}", step.needs.join(", "))
            }
            _ => style.label.to_lowercase(),
        };
        if let Some(attempt) = status::attempt_label(step) {
            state.push_str(&format!(" · {attempt}"));
        }
        let minutes = self.preferences.flow_stall_minutes;
        let stall = status::stall(step, &self.state, terminator_core::now(), minutes);
        if status::can_retry(run, step) || step.session.is_some() {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if status::can_retry(run, step) {
                        let tip = "Retry: start this step again in a new terminal";
                        if appearance::sidebar_action(ui, "RotateCw", tip).clicked() {
                            *act = Some(Act::Retry(run.dir.clone(), id.clone()));
                        }
                    }
                    if let Some(session) = &step.session {
                        let tip = "Peek screen (read-only)";
                        let response = appearance::sidebar_action(ui, "Eye", tip);
                        if response.clicked() {
                            *act = Some(Act::Peek(session.clone()));
                        } else if response.hovered() {
                            *hovered_peek = Some(session.clone());
                        }
                    }
                    self.flow_step_line(ui, (id, step, &state), act);
                });
            });
        } else {
            self.flow_step_line(ui, (id, step, &state), act);
        }
        self.flow_step_notes(ui, step, stall.as_deref());
        self.flow_step_racers(ui, step, act);
        self.flow_step_mailbox(ui, (run, id, step), act);
    }

    fn flow_step_notes(&self, ui: &mut egui::Ui, step: &StepRun, stall: Option<&str>) {
        let labels = super::gates::branch_labels(step);
        if !labels.is_empty() {
            clipped_note(ui, &labels.join(" · "));
        }
        if let Some(stall) = stall {
            clipped_note(ui, stall);
        }
        if matches!(step.status, StepStatus::Running | StepStatus::Failed) {
            for text in [&step.waits_for, &step.note].into_iter().flatten() {
                clipped_note(ui, text);
            }
        }
        if let Some(by) = &step.proposed_by {
            clipped_note(ui, &format!("Proposed by {by}"));
        }
        if let Some(port) = step.port {
            clipped_note(ui, &format!("Port: {port}"));
        }
        if !step.outputs.is_empty() {
            clipped_note(ui, &format!("Outputs: {}", step.outputs.join(", ")));
        }
    }

    fn flow_step_racers(&self, ui: &mut egui::Ui, step: &StepRun, act: &mut Option<Act>) {
        for racer in &step.racers {
            let label = match &racer.agent {
                Some(agent) => format!("#{} ({agent})", racer.index),
                None => format!("#{}", racer.index),
            };
            let diffstat = match (racer.added, racer.deleted) {
                (Some(a), Some(d)) => format!(" +{a} −{d}"),
                _ => String::new(),
            };
            let tone = status::status_tone(racer.status);
            let status_color = tone.color(&self.theme);
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.weak(format!("{label}:"));
                ui.label(
                    egui::RichText::new(racer.status.label())
                        .size(appearance::FONT_CAPTION)
                        .color(status_color),
                );
                if !diffstat.is_empty() {
                    ui.weak(diffstat);
                }
                if let Some(session) = &racer.session
                    && appearance::link(
                        ui,
                        egui::RichText::new("Terminal").size(appearance::FONT_CAPTION),
                    )
                    .clicked()
                {
                    *act = Some(Act::Go(session.clone()));
                }
                if let Some(path) = &racer.worktree_path
                    && appearance::link(
                        ui,
                        egui::RichText::new("Diff").size(appearance::FONT_CAPTION),
                    )
                    .clicked()
                {
                    *act = Some(Act::OpenDiff(path.clone()));
                }
            });
        }
    }

    pub(super) fn flow_step_mailbox(
        &mut self,
        ui: &mut egui::Ui,
        (run, id, step): (&Run, &String, &StepRun),
        act: &mut Option<Act>,
    ) {
        if run.ended()
            || step.status != StepStatus::Running
            || step.remote.is_some()
            || step.gate.is_some()
            || step.question.is_some()
        {
            return;
        }
        let key = (run.dir.clone(), id.clone());
        let open = self.flows.mail_open.contains(&key);
        let toggle_label = if step.inbox > 0 {
            format!("Inbox ({})", step.inbox)
        } else {
            "Inbox".into()
        };
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            let response = appearance::icon_label_button(appearance::IconLabelButtonInput {
                ui,
                icon: "MessageSquarePlus",
                label: &toggle_label,
                height: appearance::TOOLBAR_BUTTON,
            })
            .on_hover_text("Toggle step mailbox note composer");
            if response.clicked() {
                if open {
                    self.flows.mail_open.remove(&key);
                } else {
                    self.flows.mail_open.insert(key.clone());
                }
            }
        });
        if !open {
            return;
        }
        let draft = self.flows.mail_drafts.entry(key).or_default();
        let mut send = false;
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            let filled = !draft.trim().is_empty();
            let width = (ui.available_width() - 56.0).max(60.0);
            let field = ui.add(
                appearance::singleline(draft)
                    .hint_text("Send note to inbox…")
                    .desired_width(width),
            );
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let clicked = ui
                .add_enabled(filled, egui::Button::new("Send"))
                .on_hover_text("Store a note in this step's mailbox")
                .clicked();
            send = (clicked || entered) && filled;
        });
        if send {
            *act = Some(Act::SendMail(run.dir.clone(), id.clone()));
        }
    }

    /// The row of one step: icon, ID and `state`. A click shows its
    /// terminal.
    fn flow_step_line(
        &self,
        ui: &mut egui::Ui,
        (id, step, state): (&String, &StepRun, &str),
        act: &mut Option<Act>,
    ) {
        let style = status::step_style(step);
        let hover = if step.session.is_some() {
            format!("{}. Click to show the terminal of this step.", style.label)
        } else {
            style.label.to_owned()
        };
        let row = appearance::status_row(appearance::StatusRowInput {
            row: appearance::RowInput {
                ui,
                label: id,
                icon: style.icon,
                selected: false,
                height: ROW_HEIGHT,
                trailing: state,
                tint: appearance::color(&self.theme.text),
            },
            icon_tint: style.color(&self.theme),
            spin: style.spin,
        })
        .on_hover_text(hover);
        if row.clicked()
            && let Some(session) = &step.session
        {
            *act = Some(Act::Go(session.clone()));
        }
    }
}
