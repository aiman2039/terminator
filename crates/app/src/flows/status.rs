//! One look for the state of a flow step and run: its icon, color, spin
//! and words. The Flows tool window, the editor's cards, pins, wires and
//! run strip use it, so a state reads the same everywhere. Display only: it
//! never changes a run.
use super::Run;
use crate::*;
use terminator_core::appearance::AppearanceConfig;
use terminator_core::flow::{StepRun, StepStatus, control::RunStatus};

/// The color role of a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Running: vibrant blue, with a spin.
    Running,
    /// Done: calm purple, distinct from active running blue.
    Done,
    /// A gate or a question waits for the user: amber.
    Waits,
    /// Failed: red.
    Failed,
    /// Not reached, or cancelled: the secondary text color.
    Dim,
}

fn is_light_theme(theme: &AppearanceConfig) -> bool {
    let [r, g, b, _] = appearance::color(&theme.window).to_array();
    u32::from(r)
        .saturating_mul(299)
        .saturating_add(u32::from(g).saturating_mul(587))
        .saturating_add(u32::from(b).saturating_mul(114))
        > 128_000
}

impl Tone {
    pub(crate) fn color(self, theme: &AppearanceConfig) -> egui::Color32 {
        let light = is_light_theme(theme);
        match self {
            Self::Running if light => egui::Color32::from_rgb(0x25, 0x63, 0xEB),
            Self::Running => egui::Color32::from_rgb(0x5C, 0xA8, 0xF2),
            Self::Done if light => egui::Color32::from_rgb(0x7C, 0x3A, 0xED),
            Self::Done => egui::Color32::from_rgb(0xA7, 0x8B, 0xFA),
            Self::Waits => appearance::color(&theme.status_waiting),
            Self::Failed => appearance::color(&theme.status_failed),
            Self::Dim => appearance::color(&theme.secondary),
        }
    }
}

/// The tone for a raw `StepStatus` (for example a racer row).
pub(crate) fn status_tone(status: StepStatus) -> Tone {
    match status {
        StepStatus::Running => Tone::Running,
        StepStatus::Done => Tone::Done,
        StepStatus::Failed => Tone::Failed,
        StepStatus::Waiting | StepStatus::Cancelled | StepStatus::Skipped => Tone::Dim,
    }
}

#[cfg(test)]
impl Tone {
    pub(crate) const ALL: [Self; 5] = [
        Self::Running,
        Self::Done,
        Self::Waits,
        Self::Failed,
        Self::Dim,
    ];
}

/// How a step shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StepStyle {
    pub(crate) icon: &'static str,
    pub(crate) tone: Tone,
    /// The loader turns while the step runs.
    pub(crate) spin: bool,
    /// "Done", "Waits for your approval"...
    pub(crate) label: &'static str,
    /// The state in a word or two, for a chip: "done", "waits"...
    pub(crate) chip: &'static str,
    /// The run reached this step: not waiting to start and not cancelled.
    pub(crate) reached: bool,
}

impl StepStyle {
    pub(crate) fn color(self, theme: &AppearanceConfig) -> egui::Color32 {
        self.tone.color(theme)
    }
}

/// The one style of a step's state.
pub(crate) fn step_style(step: &StepRun) -> StepStyle {
    let style = |icon, tone, label, chip| StepStyle {
        icon,
        tone,
        spin: false,
        label,
        chip,
        reached: true,
    };
    match step.status {
        StepStatus::Running if step.remote.as_ref().is_some_and(|turn| turn.unknown) => {
            style("CircleAlert", Tone::Waits, "Unknown", "unknown")
        }
        _ if step.question.is_some() => style(
            "MessageCircleQuestion",
            Tone::Waits,
            "Waits for your answer",
            "asks",
        ),
        StepStatus::Running if step.gate.is_some() => style(
            "ShieldQuestion",
            Tone::Waits,
            "Waits for your approval",
            "waits",
        ),
        StepStatus::Waiting => StepStyle {
            reached: false,
            ..style("Circle", Tone::Dim, "Not started", "not started")
        },
        StepStatus::Running => StepStyle {
            spin: true,
            ..style("LoaderCircle", Tone::Running, "Running", "running")
        },
        StepStatus::Done => style("CircleCheck", Tone::Done, "Done", "done"),
        StepStatus::Failed => style("CircleAlert", Tone::Failed, "Failed", "failed"),
        StepStatus::Cancelled => StepStyle {
            reached: false,
            ..style("CircleStop", Tone::Dim, "Cancelled", "cancelled")
        },
        StepStatus::Skipped => StepStyle {
            reached: false,
            ..style("SkipForward", Tone::Dim, "Skipped", "skipped")
        },
    }
}

/// A gate or a question of this step waits for the user.
pub(crate) fn waits_for_user(step: &StepRun) -> bool {
    step.status == StepStatus::Running && (step.gate.is_some() || step.question.is_some())
}

/// The run's chip: one word and its tone. A running run with a gate or a
/// question "waits"; a stopped run with a failed step, or a live run that
/// waits for Retry, "failed".
pub(crate) fn run_chip(run: &Run) -> (&'static str, Tone) {
    let steps = || run.state.steps.values();
    match run.status() {
        RunStatus::Running if steps().any(waits_for_user) => ("waits", Tone::Waits),
        RunStatus::Running if run.state.held() => ("failed", Tone::Failed),
        RunStatus::Running => ("running", Tone::Running),
        RunStatus::Done => ("done", Tone::Done),
        RunStatus::Stopped if steps().any(|step| step.status == StepStatus::Failed) => {
            ("failed", Tone::Failed)
        }
        RunStatus::Stopped => ("stopped", Tone::Dim),
        RunStatus::RunnerGone => ("runner gone", Tone::Dim),
    }
}

/// Retry applies: the step failed (or was cancelled) and the run's runner
/// lives, so it can start the step again.
pub(crate) fn can_retry(run: &Run, step: &StepRun) -> bool {
    !run.ended() && step.retryable()
}

/// "attempt 2" for a retried step; nothing for the first attempt.
pub(crate) fn attempt_label(step: &StepRun) -> Option<String> {
    (step.attempt() > 1).then(|| format!("attempt {}", step.attempt()))
}

/// The stall badge of a step, from the daemon snapshot and the run state
/// only (never terminal text). Display only: it never changes the run.
/// "exited (no report)": the step's terminal ended with no hook end and no
/// `flow report`. "no activity N min": a running agent step whose newest
/// hook report (or the step's start) is at least `minutes` old; 0 is off.
pub(crate) fn stall(
    step: &StepRun,
    snapshot: &terminator_core::State,
    now: u64,
    minutes: u32,
) -> Option<String> {
    let session = step.session.as_deref()?;
    let found = snapshot.sessions.iter().find(|s| s.id == session);
    if step.exited
        || (step.status == StepStatus::Running && found.is_some_and(|s| !s.lifecycle.live()))
    {
        return Some("exited (no report)".into());
    }
    if minutes == 0
        || step.status != StepStatus::Running
        || step.gate.is_some()
        || step.question.is_some()
        || found.is_none()
    {
        return None;
    }
    let reported = snapshot
        .agents
        .iter()
        .filter(|agent| agent.session_id == session)
        .map(|agent| agent.updated)
        .max();
    // A successful poll only confirms that the worker can answer.
    let last = reported.max(step.started)?;
    let quiet = now.saturating_sub(last) / 60;
    (quiet >= u64::from(minutes)).then(|| format!("no activity {quiet} min"))
}

/// The tone of each step of a run, in flow order: one progress segment
/// each.
pub(crate) fn segments(run: &Run) -> Vec<Tone> {
    run.state
        .order
        .iter()
        .filter_map(|id| run.state.steps.get(id))
        .map(|step| step_style(step).tone)
        .collect()
}

/// Paint the progress bar of a run: one segment per step, in its state's
/// color. `left_indent` aligns with sidebar chevrons (`26.0`) or sits flush
/// (`0.0`) on the Run Page.
pub(crate) fn progress_bar(
    ui: &mut egui::Ui,
    run: &Run,
    theme: &AppearanceConfig,
    left_indent: f32,
) {
    const HEIGHT: f32 = 4.0;
    const GAP: f32 = 2.0;
    let right_inset = if left_indent > 0.0 { 6.0 } else { 0.0 };
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::hover());
    let bar = egui::Rect::from_min_max(
        egui::pos2(rect.left() + left_indent, rect.top()),
        egui::pos2(rect.right() - right_inset, rect.bottom()),
    );
    let tones = segments(run);
    if tones.is_empty() || bar.width() <= 0.0 || !ui.is_rect_visible(bar) {
        return;
    }
    let count = tones.len() as f32;
    let each = (bar.width() - GAP * (count - 1.0)) / count;
    let border = appearance::color(&theme.border);
    for (index, tone) in tones.into_iter().enumerate() {
        let left = bar.left() + index as f32 * (each + GAP);
        let segment =
            egui::Rect::from_min_size(egui::pos2(left, bar.top()), egui::vec2(each, HEIGHT));
        let fill = match tone {
            Tone::Dim => border,
            _ => tone.color(theme),
        };
        ui.painter()
            .rect_filled(segment, appearance::RADIUS_XSMALL, fill);
    }
}

/// A small status chip: `text` in the tone's color, with a light fill and
/// outline of the same color.
pub(crate) fn chip(ui: &mut egui::Ui, text: &str, color: egui::Color32) -> egui::Response {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(appearance::RADIUS_SMALL)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(appearance::FONT_CAPTION)
                    .color(color),
            )
        })
        .response
}

/// A status icon of the toolbar size in `tint`, with its spin and its
/// label as the hover text.
pub(crate) fn status_icon(
    ui: &mut egui::Ui,
    style: StepStyle,
    tint: egui::Color32,
) -> egui::Response {
    let size = egui::Vec2::splat(appearance::TOOLBAR_ICON);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    appearance::paint_status_icon(appearance::PaintStatusIconInput {
        ui,
        rect,
        icon: style.icon,
        tint,
        spin: style.spin,
    });
    if style.spin {
        ui.ctx().request_repaint();
    }
    response.on_hover_text(style.label)
}
