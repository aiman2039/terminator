//! The Swarm Board's five task columns and scannable task cards.
use super::SwarmAct;
use crate::appearance;
use eframe::egui;
use terminator_core::{
    appearance::AppearanceConfig,
    swarm::{BoardSnapshot, CHANNEL_WORK, Task, TaskState},
};

/// Width of an empty column, so the ones with tasks stay in view.
const COLLAPSED_W: f32 = 84.0;
const ACCENT_BAR_W: f32 = 3.0;

const COLUMNS: [(TaskState, &str); 5] = [
    (TaskState::Ready, "Ready"),
    (TaskState::Claimed, "Claimed"),
    (TaskState::Blocked, "Blocked"),
    (TaskState::Done, "Done"),
    (TaskState::Failed, "Failed"),
];

/// Status accent color for a task state.
pub(super) fn state_color(theme: &AppearanceConfig, state: TaskState) -> egui::Color32 {
    appearance::color(match state {
        TaskState::Claimed => &theme.status_running,
        TaskState::Blocked => &theme.status_waiting,
        TaskState::Done => &theme.accent,
        TaskState::Failed => &theme.status_failed,
        TaskState::Ready => &theme.secondary,
    })
}

/// Human-readable remaining lease duration (`<1m left`, `4m left`, `2h left`, `expired`).
pub(super) fn format_lease_remaining(lease_until: u64, now: u64) -> String {
    let rem = lease_until.saturating_sub(now);
    if rem == 0 {
        "expired".to_owned()
    } else if rem < 60 {
        "<1m left".to_owned()
    } else if rem < 3600 {
        format!("{}m left", rem / 60)
    } else {
        format!("{}h left", rem / 3600)
    }
}

pub(super) fn paint_columns(
    ui: &mut egui::Ui,
    (theme, board): (&AppearanceConfig, &BoardSnapshot),
    selected: Option<&str>,
    act: &mut Option<SwarmAct>,
) {
    let collapsed: Vec<bool> = COLUMNS
        .iter()
        .map(|(state, _)| {
            let empty = !board.tasks.iter().any(|t| t.state == *state);
            // Ready is where the first task shows.
            empty && *state != TaskState::Ready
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
                            theme,
                            board,
                            width: if collapsed { COLLAPSED_W } else { col_w },
                            state,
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
    theme: &'a AppearanceConfig,
    board: &'a BoardSnapshot,
    width: f32,
    state: TaskState,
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
            ui.vertical(|ui| {
                ui.set_width(col.width);
                ui.set_min_height((ui.available_height() - 12.0).max(200.0));
                paint_column_header(ui, col.theme, (col.state, col.title, col.items.len()));
                ui.separator();
                paint_column_cards(ui, col, act);
            });
        });
}

fn paint_column_header(
    ui: &mut egui::Ui,
    theme: &AppearanceConfig,
    (state, title, count): (TaskState, &str, usize),
) {
    ui.horizontal(|ui| {
        ui.strong(title);
        let tint = state_color(theme, state);
        let (fill, text_color) = if count > 0 {
            (tint.gamma_multiply(0.18), tint)
        } else {
            (
                ui.visuals().extreme_bg_color,
                ui.visuals().weak_text_color(),
            )
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
            .inner_margin(egui::Margin::symmetric(5, 1))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(count.to_string())
                        .small()
                        .strong()
                        .color(text_color),
                );
            });
    });
}

fn paint_column_cards(ui: &mut egui::Ui, col: &ColumnInput<'_>, act: &mut Option<SwarmAct>) {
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
                paint_task_card(ui, (col.theme, col.board, selected), (task, computer), act);
                ui.add_space(6.0);
            }
        });
}

/// A task and the remote computer that has its files.
type Card<'a> = (&'a Task, Option<&'a str>);

fn paint_task_card(
    ui: &mut egui::Ui,
    (theme, board, is_selected): (&AppearanceConfig, &BoardSnapshot, bool),
    card: Card<'_>,
    act: &mut Option<SwarmAct>,
) {
    let task = card.0;
    let stroke = if is_selected {
        egui::Stroke::new(1.5, ui.visuals().selection.bg_fill)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    // The card senses clicks before its children, so icon buttons inside still get theirs.
    let painted = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
        paint_card_body(ui, (theme, board, stroke), card, act);
    });
    #[cfg(feature = "test-support")]
    crate::diagnostics::record(
        ui.ctx(),
        &format!("swarm-card:{}", task.key),
        painted.response.rect,
    );
    if painted.response.clicked() && act.is_none() {
        *act = Some(SwarmAct::SelectTask(Some(task.key.clone())));
    }
}

fn paint_card_body(
    ui: &mut egui::Ui,
    (theme, board, stroke): (&AppearanceConfig, &BoardSnapshot, egui::Stroke),
    (task, computer): Card<'_>,
    act: &mut Option<SwarmAct>,
) {
    let accent = state_color(theme, task.state);
    let resp = egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(stroke)
        .corner_radius(egui::CornerRadius::same(appearance::RADIUS_SMALL))
        .inner_margin(egui::Margin {
            left: 10,
            right: 8,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            paint_card_header(ui, task);
            paint_elided_lines(ui, &task.brief, 2, ui.visuals().text_color());
            paint_card_meta(ui, task, computer);
            paint_card_footer(ui, (board, task), act);
        });
    let card_rect = resp.response.rect;
    let bar = egui::Rect::from_min_max(
        card_rect.min,
        egui::pos2(card_rect.min.x + ACCENT_BAR_W, card_rect.max.y),
    );
    ui.painter().rect_filled(
        bar,
        egui::CornerRadius {
            nw: appearance::RADIUS_SMALL,
            sw: appearance::RADIUS_SMALL,
            ne: 0,
            se: 0,
        },
        accent,
    );
}

fn paint_card_header(ui: &mut egui::Ui, task: &Task) {
    ui.horizontal_wrapped(|ui| {
        if task.state == TaskState::Claimed {
            ui.add(egui::Spinner::new().size(appearance::FONT_SMALL));
        }
        ui.strong(&task.key);
        ui.weak(format!("[{}]", task.role));
        if task.channel != CHANNEL_WORK {
            ui.colored_label(ui.visuals().warn_fg_color, &task.channel);
        }
    });
}

fn paint_card_meta(ui: &mut egui::Ui, task: &Task, computer: Option<&str>) {
    if !task.needs.is_empty() {
        ui.weak(format!("needs: {}", task.needs.join(", ")));
    }
    if let Some(actor) = &task.claimed_by {
        let now = terminator_core::now();
        let lease = task
            .lease_until
            .map(|until| format!(" · {}", format_lease_remaining(until, now)))
            .unwrap_or_default();
        ui.weak(format!("{actor}{lease}"));
    }
    if let Some(computer) = computer {
        ui.weak(format!("on {computer}"));
    }
    // The brief of a decision starts with its question, the reason.
    if let Some(reason) = &task.block_reason
        && !task.brief.starts_with(reason.as_str())
    {
        paint_elided_lines(ui, reason, 2, ui.visuals().warn_fg_color);
    }
    if task.state == TaskState::Failed
        && let Some(note) = &task.result_note
    {
        paint_elided_lines(ui, note, 3, ui.visuals().error_fg_color);
    }
}

fn paint_card_footer(
    ui: &mut egui::Ui,
    (board, task): (&BoardSnapshot, &Task),
    act: &mut Option<SwarmAct>,
) {
    let failed = task.state == TaskState::Failed;
    let has_actions = failed || task.session_id.is_some() || task.worktree_path.is_some();
    if !has_actions && task.worktree_name.is_none() {
        return;
    }
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        if task.worktree_name.is_some() {
            ui.weak("worktree");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(sid) = &task.session_id {
                if appearance::sidebar_action(ui, "Terminal", "Open worker terminal").clicked() {
                    *act = Some(SwarmAct::FocusSession(sid.clone()));
                }
                if appearance::sidebar_action(ui, "Eye", "Peek session").clicked() {
                    *act = Some(SwarmAct::PeekSession(sid.clone()));
                }
            }
            if let Some(wt) = &task.worktree_path
                && appearance::sidebar_action(ui, "FileDiff", "Open worktree diff").clicked()
            {
                *act = Some(SwarmAct::OpenWorktreeDiff(wt.clone()));
            }
            if failed && appearance::sidebar_action(ui, "RefreshCw", "Retry this task").clicked() {
                *act = Some(SwarmAct::ReopenTask(board.dir.clone(), task.key.clone()));
            }
        });
    });
}

/// `full_text` on at most `max_rows` lines; hover shows the rest.
pub(super) fn paint_elided_lines(
    ui: &mut egui::Ui,
    full_text: &str,
    max_rows: usize,
    color: egui::Color32,
) {
    let single = terminator_core::one_line(full_text);
    let width = ui.available_width().max(24.0);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple(single, font, color, width);
    job.wrap.max_rows = max_rows;
    let galley = ui.painter().layout_job(job);
    let elided = galley.elided;
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    if elided {
        response.on_hover_text(full_text);
    }
}
