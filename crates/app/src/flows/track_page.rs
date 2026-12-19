//! The Agent track page (a center page): each agent terminal of the live
//! flow runs of the selected project is one lane. The left of a lane is
//! the agent's desk (state, step, Peek, Terminal, Retry, mailbox); the
//! right is the track of the flow's steps with the agent's place on it.
//! A gate or a question that waits shows in its lane with its answer.
//!
//! The page reads the run state files that the Flows tool window reads.
//! Each button is an explicit click that goes through the same `Act` as
//! that window; the page starts no step and types into no terminal.
use super::panel::Act;
use super::runs_view::Need;
use super::status::{self, Tone};
use super::track::{self, Board, Lane};
use super::{Run, track_paint};
use crate::*;
use std::collections::HashMap;
use std::path::PathBuf;
use terminator_core::flow::report::{self, RunEvent};
use terminator_core::flow::{StepStatus, control};

/// The width of a lane's desk.
const DESK: f32 = 260.0;
/// Most events shown for one run.
pub(super) const EVENTS: usize = 5;

/// The title and icon of the Agent track tab.
pub(crate) const TRACK_TAB_TITLE: &str = "Agent track";
pub(crate) const TRACK_TAB_ICON: &str = "AgentMultiple";

impl App {
    /// Opens the Agent track of the selected project as a workspace tab,
    /// or shows that tab when it is open. The tab stays open as other tabs
    /// do.
    pub(crate) fn open_agent_track(&mut self) {
        let Some(project) = self.selected_project().cloned() else {
            self.info = Some("Select a project to see its Agent track.".into());
            return;
        };
        self.hide_center_overlay();
        let origin = self
            .active_session
            .as_ref()
            .map(|sid| Tab::Terminal(sid.clone()));
        let after = self.editor_target(&project.id, origin.as_ref(), None);
        let tab = Tab::Document {
            path: project.path,
            kind: crate::document_view::DocumentKind::Track,
        };
        let _ = self
            .update_tx
            .send(Update::OpenDocument(project.id, tab, after));
    }

    /// The content of the Agent track tab.
    pub(crate) fn agent_track_view(&mut self, ui: &mut egui::Ui) {
        self.poll_flow_runs(ui.ctx());
        let mut act = None;
        egui::Frame::new().inner_margin(12).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                ui.strong(TRACK_TAB_TITLE);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if appearance::sidebar_action(ui, "Play", "Run flow…").clicked() {
                        act = Some(Act::RunFlow);
                    }
                });
            });
            ui.add_space(8.0);
            self.agent_track_body(ui, &mut act);
        });
        if let Some(act) = act {
            self.apply_flow_act(act);
        }
    }

    fn agent_track_body(&mut self, ui: &mut egui::Ui, act: &mut Option<Act>) {
        let runs = std::mem::take(&mut self.flows.runs);
        let live = track::live_runs(&runs, self.selected.as_deref());
        if live.is_empty() {
            ui.weak("No flow runs now. Run a flow to see its agents on the track.");
        }
        egui::ScrollArea::vertical()
            .id_salt("agent-track")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for run in live {
                    self.track_run(ui, run, act);
                    ui.add_space(12.0);
                }
            });
        // Taken only to draw without a clone; nothing changes them meanwhile.
        self.flows.runs = runs;
    }

    /// One run: its header with the limit, its lanes, then the gates with
    /// no lane, the shared pit and the newest events.
    fn track_run(&mut self, ui: &mut egui::Ui, run: &Run, act: &mut Option<Act>) {
        let board = track::board(run);
        self.track_run_header(ui, (run, &board), act);
        ui.separator();
        for lane in &board.lanes {
            self.track_lane(ui, (run, &board, lane), act);
            ui.separator();
        }
        for (id, gate) in &board.gates {
            let need = Need {
                run,
                step: id.as_str(),
                state: gate,
            };
            self.track_bubble(ui, &need, act);
        }
        track_rest(ui, &board);
        self.track_events(ui, run);
    }

    /// The flow name, the run's chip, "Agents 2 of 4" with the limit's
    /// minus and plus, and Cancel run.
    fn track_run_header(
        &mut self,
        ui: &mut egui::Ui,
        (run, board): (&Run, &Board<'_>),
        act: &mut Option<Act>,
    ) {
        let (word, tone) = status::run_chip(run);
        let limit = run.state.max_parallel;
        ui.horizontal(|ui| {
            ui.strong(&run.state.flow);
            status::chip(ui, word, tone.color(&self.theme));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if appearance::sidebar_action(ui, "Square", "Cancel run…").clicked() {
                    *act = Some(Act::AskCancel(run.dir.clone()));
                }
                // A run of an older runner has no limit to change.
                if limit == 0 {
                    ui.weak(format!("Agents {}", board.busy));
                    return;
                }
                let more = limit < control::MAX_PARALLEL;
                let tip = "One more agent can run at one time";
                if more && appearance::sidebar_action(ui, "Plus", tip).clicked() {
                    *act = Some(Act::Limit(run.dir.clone(), limit.saturating_add(1)));
                }
                let tip = "One agent fewer at one time. Running agents continue";
                if limit > 1 && appearance::sidebar_action(ui, "Minus", tip).clicked() {
                    *act = Some(Act::Limit(run.dir.clone(), limit.saturating_sub(1)));
                }
                ui.label(format!("Agents {} of {limit}", board.busy))
                    .on_hover_text("The agents that run now, and the most at one time");
            });
        });
    }

    /// One lane: the desk at the left, the track and the bubble at the right.
    fn track_lane(
        &mut self,
        ui: &mut egui::Ui,
        (run, board, lane): (&Run, &Board<'_>, &Lane<'_>),
        act: &mut Option<Act>,
    ) {
        let tone = lane_tone(lane);
        let color = tone.color(&self.theme);
        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2(DESK, 0.0), |ui| {
                ui.set_width(DESK);
                ui.vertical(|ui| self.track_desk(ui, (run, lane, color), act));
            });
            ui.vertical(|ui| {
                let now = ui.input(|input| input.time);
                track_paint::track(
                    ui,
                    track_paint::Track {
                        parts: &board.parts,
                        place: lane.place,
                        color,
                        line: appearance::color(&self.theme.border),
                        ink: appearance::color(&self.theme.window),
                        text: appearance::color(&self.theme.secondary),
                        initials: &self.lane_initials(lane),
                        live: lane.status() == StepStatus::Running && tone == Tone::Running,
                        time: now,
                    },
                );
                self.track_under(ui, (run, lane), act);
            });
        });
    }

    /// The agent's name and state, its step, and its buttons.
    fn track_desk(
        &mut self,
        ui: &mut egui::Ui,
        (run, lane, color): (&Run, &Lane<'_>, egui::Color32),
        act: &mut Option<Act>,
    ) {
        ui.strong(self.lane_name(lane));
        state_line(ui, self.lane_state(lane), color);
        let mut what = vec![lane.step.clone()];
        what.extend(status::attempt_label(lane.state));
        what.extend(super::gates::branch_labels(lane.state));
        if let Some((added, deleted)) = lane.racer.and_then(|r| r.added.zip(r.deleted)) {
            what.push(format!("+{added} −{deleted}"));
        }
        ui.label(
            egui::RichText::new(what.join(" · "))
                .size(appearance::FONT_CAPTION)
                .weak(),
        );
        if let Some(remote) = &lane.state.remote {
            ui.label(caption(remote.summary()));
        }
        // The agent's own numbers of a step that ran with no terminal.
        let usage = lane.job().map(terminator_core::flow::Job::usage_text);
        if let Some(usage) = usage.filter(|text| !text.is_empty()) {
            ui.label(caption(usage));
        }
        ui.horizontal(|ui| {
            use super::run_page::results;
            let result = if let Some(turn) = &lane.state.remote {
                results::remote_file(&run.dir, turn)
            } else {
                lane.job().and_then(|job| {
                    results::job_file(&run.dir, lane.step, lane.racer.map(|r| r.index), job)
                })
            };
            if let Some(result) = result
                && appearance::sidebar_action(ui, "FileText", "Show the agent's answer").clicked()
            {
                *act = Some(Act::OpenResult(result));
            }
            if let Some(session) = lane.job().and_then(|job| job.agent_session.as_ref())
                && appearance::sidebar_action(ui, "Copy", "Copy the agent's session ID").clicked()
            {
                ui.ctx().copy_text(session.clone());
            }
            if let Some(session) = lane.session() {
                if appearance::sidebar_action(ui, "Eye", "Peek screen (read-only)").clicked() {
                    *act = Some(Act::Peek(session.clone()));
                }
                if appearance::sidebar_action(ui, "Terminal", "Show the terminal").clicked() {
                    *act = Some(Act::Go(session.clone()));
                }
            }
            let worktree = lane.racer.and_then(|racer| racer.worktree_path.as_ref());
            if let Some(path) = worktree.or(lane.state.worktree_path.as_ref())
                && appearance::sidebar_action(ui, "GitCompareArrows", "Open the changes").clicked()
            {
                *act = Some(Act::OpenDiff(path.clone()));
            }
            let tip = "Retry: start this step again in a new terminal";
            if status::can_retry(run, lane.state)
                && appearance::sidebar_action(ui, "RefreshCw", tip).clicked()
            {
                *act = Some(Act::Retry(run.dir.clone(), lane.step.clone()));
            }
        });
    }

    /// Under the track: the bubble of a question or a gate that waits, the
    /// lane's own pit, and the mailbox field of a running step.
    fn track_under(
        &mut self,
        ui: &mut egui::Ui,
        (run, lane): (&Run, &Lane<'_>),
        act: &mut Option<Act>,
    ) {
        if lane.asks() {
            let need = Need {
                run,
                step: lane.step.as_str(),
                state: lane.state,
            };
            self.track_bubble(ui, &need, act);
        } else if let Some((id, gate)) = lane.gate {
            let need = Need {
                run,
                step: id.as_str(),
                state: gate,
            };
            self.track_bubble(ui, &need, act);
        }
        if !lane.pit.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(caption(format!("In the pit: {}", lane.pit.len())));
                for id in &lane.pit {
                    status::chip(ui, id, appearance::color(&self.theme.secondary));
                }
            });
        }
        // One mailbox for a step: a race shows it on its first racer.
        if lane.racer.is_none_or(|racer| racer.index == 1) {
            self.flow_step_mailbox(ui, (run, lane.step, lane.state), act);
        }
    }

    /// The amber card of a gate or a question, with its answer buttons.
    fn track_bubble(&mut self, ui: &mut egui::Ui, need: &Need<'_>, act: &mut Option<Act>) {
        let amber = Tone::Waits.color(&self.theme);
        egui::Frame::new()
            .fill(amber.gamma_multiply(0.06))
            .stroke(egui::Stroke::new(1.0, amber.gamma_multiply(0.5)))
            .corner_radius(appearance::RADIUS_MEDIUM)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.need_card(ui, need, act);
            });
        ui.add_space(4.0);
    }

    /// The newest events of a run, from its `events.jsonl`.
    pub(super) fn track_events(&self, ui: &mut egui::Ui, run: &Run) {
        let events = self
            .flows
            .events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(events) = events.get(&run.dir).filter(|events| !events.is_empty()) else {
            return;
        };
        ui.add_space(4.0);
        ui.label(caption("Live events".to_owned()));
        let now = terminator_core::now();
        for event in events.iter().rev() {
            let step = event.step.as_deref().unwrap_or("run");
            let detail = event.detail.as_deref().unwrap_or_default();
            let what = event.kind.replace('_', " ");
            let ago = agent_presence::ago(event.at, now);
            ui.label(caption(format!("{ago}  {step}: {what} {detail}")));
        }
    }

    /// "CL" for a Claude Code terminal, "R2" for racer 2, "SH" for a shell.
    fn lane_initials(&self, lane: &Lane<'_>) -> String {
        if let Some(racer) = lane.racer {
            return format!("R{}", racer.index);
        }
        let kind = self.lane_agent(lane).unwrap_or("sh");
        kind.chars().take(2).collect::<String>().to_uppercase()
    }

    /// The kind of the agent that reported hooks in this lane's terminal.
    fn lane_agent(&self, lane: &Lane<'_>) -> Option<&str> {
        if let Some(remote) = &lane.state.remote {
            return Some(remote.target.provider.command());
        }
        // Only Claude Code runs as a background process.
        if lane.job().is_some() {
            return Some("claude");
        }
        let session = lane.session()?;
        let agents = self.state.agents.iter();
        agents
            .filter(|agent| &agent.session_id == session && agent.parent_invocation_id.is_none())
            .max_by_key(|agent| agent.updated)
            .map(|agent| agent.kind.as_str())
    }

    fn lane_name(&self, lane: &Lane<'_>) -> String {
        let agent = lane.racer.and_then(|racer| racer.agent.as_deref());
        let kind = agent.or(self.lane_agent(lane)).unwrap_or("shell");
        match lane.racer {
            Some(racer) => format!("{kind} · racer {}", racer.index),
            None => kind.to_owned(),
        }
    }

    /// The state of the lane's agent in words, with the stall badge, what
    /// it waits for, or why it failed.
    fn lane_state(&self, lane: &Lane<'_>) -> String {
        let style = status::step_style(lane.state);
        let minutes = self.preferences.flow_stall_minutes;
        let stall = status::stall(lane.state, &self.state, terminator_core::now(), minutes);
        let (label, more) = match lane.racer {
            Some(racer) => (
                format!("{:?}", racer.status),
                racer.waits_for.clone().or_else(|| racer.note.clone()),
            ),
            None if lane.gate.is_some() => ("Waits for you at a gate".to_owned(), None),
            None => (
                style.label.to_owned(),
                stall
                    .or_else(|| lane.state.waits_for.clone())
                    .or_else(|| lane.state.note.clone()),
            ),
        };
        match more.as_deref().and_then(|text| text.lines().next()) {
            Some(more) => format!("{label} · {more}"),
            None => label,
        }
    }
}

/// The tone of a lane: its racer's status, else its step's style. A done
/// step whose gate waits is amber.
fn lane_tone(lane: &Lane<'_>) -> Tone {
    if lane.status() == StepStatus::Running
        && lane.state.remote.as_ref().is_some_and(|turn| turn.unknown)
    {
        return Tone::Waits;
    }
    if lane.asks() || (lane.gate.is_some() && lane.status() == StepStatus::Done) {
        return Tone::Waits;
    }
    match lane.status() {
        StepStatus::Running => Tone::Running,
        StepStatus::Done => Tone::Done,
        StepStatus::Failed => Tone::Failed,
        _ => Tone::Dim,
    }
}

/// The newest events of each run that did not end, by run folder.
pub(super) type Events = std::sync::Arc<std::sync::Mutex<HashMap<PathBuf, Vec<RunEvent>>>>;

/// Reads the newest events of the runs that did not end. Blocking: the
/// worker thread that reads the runs calls it.
pub(super) fn read_events(runs: &[Run], events: &Events) {
    let read = runs
        .iter()
        .filter(|run| !run.ended())
        .map(|run| (run.dir.clone(), report::last_events(&run.dir, EVENTS)))
        .collect();
    *events.lock().unwrap_or_else(|poison| poison.into_inner()) = read;
}

/// The lane's state in at most two rows of the desk; a longer text shows
/// in full on hover.
fn state_line(ui: &mut egui::Ui, text: String, color: egui::Color32) {
    let galley = state_galley(ui, &text, color);
    let elided = galley.elided;
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    if elided {
        response.on_hover_text(text);
    }
}

pub(super) fn state_galley(
    ui: &egui::Ui,
    text: &str,
    color: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, DESK);
    job.wrap.max_rows = 2;
    ui.painter().layout_job(job)
}

fn caption(text: String) -> egui::RichText {
    egui::RichText::new(text)
        .size(appearance::FONT_CAPTION)
        .weak()
}

/// The steps that can start and wait for a free slot.
fn track_rest(ui: &mut egui::Ui, board: &Board<'_>) {
    if board.pit.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(caption(format!(
            "Shared pit: {} wait for a free slot",
            board.pit.len()
        )));
        for id in &board.pit {
            status::chip(ui, id, ui.visuals().weak_text_color());
        }
    });
}
