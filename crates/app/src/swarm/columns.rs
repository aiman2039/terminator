//! The Swarm Board's five task columns and task cards.
use super::SwarmAct;
use crate::*;
use terminator_core::swarm::{BoardSnapshot, CHANNEL_WORK, Task, TaskState};

/// Width of an empty Blocked or Failed column.
const COLLAPSED_W: f32 = 84.0;

const COLUMNS: [(TaskState, &str); 5] = [
    (TaskState::Ready, "Ready"),
    (TaskState::Claimed, "Claimed"),
    (TaskState::Blocked, "Blocked"),
    (TaskState::Done, "Done"),
    (TaskState::Failed, "Failed"),
];

pub(super) fn paint_columns(
    ui: &mut egui::Ui,
    board: &BoardSnapshot,
    selected: Option<&str>,
    act: &mut Option<SwarmAct>,
) {
    let collapsed: Vec<bool> = COLUMNS
        .iter()
        .map(|(state, _)| {
            matches!(state, TaskState::Blocked | TaskState::Failed)
                && !board.tasks.iter().any(|t| t.state == *state)
        })
        .collect();
    let narrow = collapsed.iter().filter(|c| **c).count() as f32;
    let wide = (COLUMNS.len() as f32 - narrow).max(1.0);
    let gaps = 8.0 * COLUMNS.len() as f32 + 16.0 * COLUMNS.len() as f32;
    let col_w = ((ui.available_width() - gaps - narrow * COLLAPSED_W) / wide).max(150.0);
    egui::ScrollArea::horizontal()
        .id_salt("swarm-columns-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                for ((state, title), collapsed) in COLUMNS.into_iter().zip(collapsed) {
                    let items: Vec<&Task> =
                        board.tasks.iter().filter(|t| t.state == state).collect();
                    paint_column(
                        ui,
                        &ColumnInput {
                            board,
                            width: if collapsed { COLLAPSED_W } else { col_w },
                            title,
                            items: &items,
                            selected,
                        },
                        act,
                    );
                }
            });
        });
}

struct ColumnInput<'a> {
    board: &'a BoardSnapshot,
    width: f32,
    title: &'a str,
    items: &'a [&'a Task],
    selected: Option<&'a str>,
}

fn paint_column(ui: &mut egui::Ui, col: &ColumnInput<'_>, act: &mut Option<SwarmAct>) {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_MEDIUM))
        .inner_margin(8)
        .show(ui, |ui| {
            // The parent row is horizontal; stack header, rule, and cards.
            ui.vertical(|ui| {
                ui.set_width(col.width);
                ui.set_min_height((ui.available_height() - 12.0).max(200.0));
                ui.horizontal(|ui| {
                    ui.strong(col.title);
                    ui.weak(format!("({})", col.items.len()));
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("swarm-col", col.title))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if col.items.is_empty() {
                            ui.weak("Empty");
                            return;
                        }
                        for task in col.items {
                            let computer = col
                                .board
                                .placements
                                .get(&task.key)
                                .and_then(|place| place.run.as_ref())
                                .map(|run| run.worker.name.as_str());
                            let selected = col.selected == Some(task.key.as_str());
                            paint_task_card(ui, (task, computer), selected, act);
                            ui.add_space(6.0);
                        }
                    });
            });
        });
}

/// A task and the remote computer that has its files.
type Card<'a> = (&'a Task, Option<&'a str>);

fn paint_task_card(
    ui: &mut egui::Ui,
    card: Card<'_>,
    is_selected: bool,
    act: &mut Option<SwarmAct>,
) {
    let task = card.0;
    let stroke = if is_selected {
        egui::Stroke::new(1.5, ui.visuals().selection.bg_fill)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    // The card senses clicks before its children, so the Terminal button
    // inside still gets its own.
    let painted = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
        paint_card_body(ui, card, stroke, act);
    });
    if painted.response.clicked() && act.is_none() {
        *act = Some(SwarmAct::SelectTask(Some(task.key.clone())));
    }
}

fn paint_card_body(
    ui: &mut egui::Ui,
    (task, computer): Card<'_>,
    stroke: egui::Stroke,
    act: &mut Option<SwarmAct>,
) {
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(&task.key);
                ui.weak(format!("[{}]", task.role));
                if task.channel != CHANNEL_WORK {
                    ui.colored_label(ui.visuals().warn_fg_color, &task.channel);
                }
            });
            let preview: String = task.brief.chars().take(90).collect();
            ui.small(preview);
            if !task.needs.is_empty() {
                ui.weak(format!("needs: {}", task.needs.join(", ")));
            }
            if let Some(actor) = &task.claimed_by {
                let lease = task
                    .lease_until
                    .map(|u| u.saturating_sub(terminator_core::now()))
                    .map_or_else(String::new, |s| format!(" · {s}s lease"));
                ui.weak(format!("{actor}{lease}"));
            }
            if let Some(computer) = computer {
                ui.weak(format!("on {computer}"));
            }
            if let Some(reason) = &task.block_reason {
                let short: String = reason.chars().take(60).collect();
                ui.colored_label(ui.visuals().warn_fg_color, short);
            }
            ui.horizontal(|ui| {
                if task.worktree_name.is_some() {
                    ui.weak("worktree");
                }
                if task.state == TaskState::Claimed
                    && let Some(sid) = &task.session_id
                    && ui
                        .small_button("Terminal")
                        .on_hover_text("Open this worker's terminal")
                        .clicked()
                {
                    *act = Some(SwarmAct::FocusSession(sid.clone()));
                }
            });
        });
}
