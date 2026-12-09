//! Paints one lane's track on the Agent track page: the line of the
//! flow's parts (the pit, each step, the finish), the trail behind the
//! agent and the agent's marker. A working agent's trail moves and its
//! marker has a ring. Display only.
use crate::*;

/// Height of the track row, and of the names under it.
const HEIGHT: f32 = 40.0;
const NAMES: f32 = 16.0;
/// Radius of the agent's marker.
const MARKER: f32 = 13.0;
/// Narrowest part that shows its name.
const NAMED: f32 = 56.0;
/// Length of one dash of a working agent's trail, and its speed.
const DASH: f32 = 10.0;
const SPEED: f64 = 24.0;

/// One lane's track.
pub(super) struct Track<'a> {
    /// The names of the parts, from the pit to the finish.
    pub(super) parts: &'a [&'a str],
    /// The agent's place: 0 is the start, 1 the finish.
    pub(super) place: f32,
    /// The color of the agent's state.
    pub(super) color: egui::Color32,
    pub(super) line: egui::Color32,
    /// The color of the initials on the marker.
    pub(super) ink: egui::Color32,
    pub(super) text: egui::Color32,
    pub(super) initials: &'a str,
    /// The agent works now: the trail moves.
    pub(super) live: bool,
    /// The frame time in seconds, for the motion.
    pub(super) time: f64,
}

/// Paints `track` across the available width.
pub(super) fn track(ui: &mut egui::Ui, track: Track<'_>) {
    let size = egui::vec2(ui.available_width().max(120.0), HEIGHT + NAMES);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    if !ui.is_rect_visible(rect) || track.parts.is_empty() {
        return;
    }
    // Room for the marker at each end.
    let lane = egui::Rect::from_min_max(
        egui::pos2(rect.left() + MARKER, rect.top()),
        egui::pos2(rect.right() - MARKER, rect.top() + HEIGHT),
    );
    let middle = lane.center().y;
    let at = lane.left() + lane.width() * track.place;
    parts(ui, &track, lane, at);
    let rail = |from: f32, to: f32| {
        egui::Rect::from_min_max(egui::pos2(from, middle - 2.0), egui::pos2(to, middle + 2.0))
    };
    let painter = ui.painter();
    painter.rect_filled(
        rail(lane.left(), lane.right()),
        appearance::RADIUS_XSMALL,
        track.line,
    );
    if track.live {
        // Dashes that move to the agent.
        let (shift, pulse) = motion(track.time);
        let mut left = lane.left() + shift - DASH * 2.0;
        while left < at {
            let dash = rail(left.max(lane.left()), (left + DASH).min(at));
            if dash.width() > 0.0 {
                painter.rect_filled(dash, appearance::RADIUS_XSMALL, track.color);
            }
            left += DASH * 2.0;
        }
        let ring = track.color.gamma_multiply(1.0 - pulse);
        painter.circle_stroke(
            egui::pos2(at, middle),
            MARKER + 9.0 * pulse,
            egui::Stroke::new(2.0, ring),
        );
        ui.ctx().request_repaint();
    } else {
        painter.rect_filled(
            rail(lane.left(), at),
            appearance::RADIUS_XSMALL,
            track.color,
        );
    }
    painter.circle_filled(egui::pos2(at, middle), MARKER, track.color);
    painter.text(
        egui::pos2(at, middle),
        egui::Align2::CENTER_CENTER,
        track.initials,
        egui::FontId::proportional(appearance::FONT_CAPTION),
        track.ink,
    );
}

/// At `time`: how far the dashes moved, and how far the ring grew (0 to 1).
#[expect(clippy::cast_possible_truncation, reason = "Each value is below 20.")]
fn motion(time: f64) -> (f32, f32) {
    let shift = (time * SPEED).rem_euclid(f64::from(DASH * 2.0));
    (shift as f32, (time * 0.7).fract() as f32)
}

/// The borders between the parts, the finish squares, and the names of
/// the parts that are wide enough. The agent's part always shows its name.
fn parts(ui: &egui::Ui, track: &Track<'_>, lane: egui::Rect, at: f32) {
    let painter = ui.painter();
    let count = track.parts.len();
    let width = lane.width() / count as f32;
    let font = egui::FontId::proportional(appearance::FONT_CAPTION);
    for (index, name) in track.parts.iter().enumerate() {
        let left = lane.left() + width * index as f32;
        let part = egui::Rect::from_min_size(
            egui::pos2(left, lane.top()),
            egui::vec2(width, lane.height()),
        );
        let last = index == count.saturating_sub(1);
        if last {
            finish(painter, part, track.line);
        } else {
            let edge = egui::Stroke::new(1.0, track.line);
            painter.vline(part.right(), part.y_range(), edge);
        }
        let here = part.x_range().contains(at);
        if width < NAMED && !here {
            continue;
        }
        let name = painter.layout_no_wrap((*name).to_owned(), font.clone(), track.text);
        // The agent's part can be narrow: its name stays in the lane.
        let half = name.size().x / 2.0;
        let center = part.center().x.clamp(
            lane.left() + half,
            (lane.right() - half).max(lane.left() + half),
        );
        let color = if here { track.color } else { track.text };
        painter.galley(egui::pos2(center - half, lane.bottom() + 2.0), name, color);
    }
}

/// The finish part: two columns of squares, like a finish flag.
fn finish(painter: &egui::Painter, part: egui::Rect, color: egui::Color32) {
    const SQUARE: f32 = 6.0;
    let mut top = part.top();
    let mut even = true;
    while top + SQUARE <= part.bottom() {
        // Each row fills the column that the row above left empty.
        let left = part.left() + if even { 0.0 } else { SQUARE };
        let square = egui::Rect::from_min_size(egui::pos2(left, top), egui::Vec2::splat(SQUARE));
        painter.rect_filled(square, egui::CornerRadius::ZERO, color);
        top += SQUARE;
        even = !even;
    }
}
