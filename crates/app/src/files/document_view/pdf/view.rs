//! Paints a PDF tab: a header row, then the pages in one scroll area.
//! Pages show as white placeholders sized from the page until their
//! render arrives; links and other PDF actions are not followed.
use super::{PdfState, layout};
use crate::app::OpenFileModeInput;
use crate::document_view::DocumentKind;
use crate::shortcuts::{self, Action};
use crate::{App, Job, Tab, appearance, services};
use eframe::egui;
use std::path::Path;

/// A view change from the header row or a key.
#[derive(Clone, Copy, PartialEq)]
enum Command {
    ZoomIn,
    ZoomOut,
    FitWidth,
    Page(PageMove),
}

#[derive(Clone, Copy, PartialEq)]
enum PageMove {
    Previous,
    Next,
    First,
    Last,
}

impl App {
    pub(crate) fn pdf_view(&mut self, ui: &mut egui::Ui, path: &Path) {
        self.tables.pdfs.mark_visible(path);
        let mut as_text = false;
        let mut reload = false;
        let mut command = None;
        appearance::wrapping_path_row(ui, &services::compact_path(path), |ui| {
            if appearance::sidebar_action(ui, "ZoomOut", "Zoom out").clicked() {
                command = Some(Command::ZoomOut);
            }
            if appearance::sidebar_action(ui, "ZoomIn", "Zoom in").clicked() {
                command = Some(Command::ZoomIn);
            }
            if appearance::sidebar_action(ui, "Maximize", "Fit width").clicked() {
                command = Some(Command::FitWidth);
            }
            reload = appearance::sidebar_action(ui, "RefreshCw", "Reload PDF").clicked();
            as_text = appearance::sidebar_action(ui, "FileText", "Open as text").clicked();
            if appearance::sidebar_action(ui, "ExternalLink", "Open externally").clicked() {
                let _ = self.jobs.send(Job::External(path.into()));
            }
        });
        if self.pdf_has_keys(ui.ctx(), path) {
            command = command.or_else(|| key_command(ui.ctx()));
        }
        let services = self.services.clone();
        let Some(state) = self.tables.pdfs.state(&services, path, reload) else {
            ui.weak("Close another PDF to load this file.");
            return;
        };
        if let Some(error) = state.error.clone() {
            ui.colored_label(ui.visuals().error_fg_color, error);
            as_text |= ui.link("Open as text").clicked();
        } else if state.document.is_none() {
            ui.spinner();
            if !state.loading() {
                // A cancelled load starts again on the next paint.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
        } else {
            let visible = pages_view(ui, state, command, path);
            state.keep_renders(&visible.iter().map(|(page, _)| *page).collect());
            for (page, scale) in visible {
                self.tables
                    .pdfs
                    .request_page(&services, path, (page, scale));
            }
        }
        if as_text {
            self.open_file_mode(OpenFileModeInput {
                path: path.into(),
                line: None,
                split: None,
                external: false,
                text: true,
            });
        }
    }

    /// Zoom and page keys reach a PDF only while it is the focused pane
    /// and no terminal, text field, dialog or picker has the keyboard.
    fn pdf_has_keys(&self, ctx: &egui::Context, path: &Path) -> bool {
        let active = self
            .selected
            .as_ref()
            .and_then(|project| self.layouts.get(project))
            .and_then(|workspace| workspace.active_pane());
        let focused = matches!(
            active,
            Some(Tab::Document { path: shown, kind: DocumentKind::Pdf }) if shown == path
        );
        focused
            && self.shortcut_allowed(Action::NewBrowser)
            && !shortcuts::terminal_has_focus(ctx)
            && !self.text_input_focused(ctx)
    }
}

/// Cmd +/-/0 (Ctrl on Linux), Page Up/Down, Home and End.
fn key_command(ctx: &egui::Context) -> Option<Command> {
    let pressed = |modifiers, key| ctx.input_mut(|input| input.consume_key(modifiers, key));
    let command = egui::Modifiers::COMMAND;
    let none = egui::Modifiers::NONE;
    [
        (command, egui::Key::Equals, Command::ZoomIn),
        (command, egui::Key::Plus, Command::ZoomIn),
        (command, egui::Key::Minus, Command::ZoomOut),
        (command, egui::Key::Num0, Command::FitWidth),
        (none, egui::Key::PageUp, Command::Page(PageMove::Previous)),
        (none, egui::Key::PageDown, Command::Page(PageMove::Next)),
        (none, egui::Key::Home, Command::Page(PageMove::First)),
        (none, egui::Key::End, Command::Page(PageMove::Last)),
    ]
    .into_iter()
    .find(|(modifiers, key, _)| pressed(*modifiers, *key))
    .map(|(_, _, command)| command)
}

/// Applies `command`, paints the pages, and returns the visible pages
/// with the render scale each needs.
fn pages_view(
    ui: &mut egui::Ui,
    state: &mut PdfState,
    command: Option<Command>,
    path: &Path,
) -> Vec<(usize, f32)> {
    let Some(document) = state.document.clone() else {
        return Vec::new();
    };
    let count = document.pages();
    let widest = (0..count)
        .map(|page| document.layout_size(page).x)
        .fold(1.0, f32::max);
    let available = ui.available_width();
    let current = if state.fit_width {
        layout::fit_zoom(widest, available)
    } else {
        layout::clamp_zoom(state.zoom)
    };
    match command {
        Some(Command::ZoomIn | Command::ZoomOut) => {
            state.fit_width = false;
            state.zoom = layout::zoom_step(current, command == Some(Command::ZoomIn));
        }
        Some(Command::FitWidth) => state.fit_width = true,
        Some(Command::Page(step)) => state.jump = Some(target_page(state.page, count, step)),
        None => {}
    }
    let zoom = if state.fit_width {
        current
    } else {
        layout::clamp_zoom(state.zoom)
    };
    let (tops, total) =
        layout::page_tops((0..count).map(|page| document.layout_size(page).y), zoom);
    ui.weak(format!(
        "Page {} of {count} · {:.0}%",
        state.page.saturating_add(1).min(count),
        zoom * 100.0
    ));
    let content_width = available.max(widest * zoom + 2.0 * layout::GAP);
    let mut area = egui::ScrollArea::both()
        .id_salt(("pdf-scroll", path))
        .auto_shrink([false, false]);
    if let Some(page) = state.jump.take() {
        let top = tops.get(page).copied().unwrap_or(0.0);
        area = area.vertical_scroll_offset((top - layout::GAP).max(0.0));
    }
    let ppp = ui.ctx().pixels_per_point();
    let mut visible = Vec::new();
    area.show_viewport(ui, |ui, viewport| {
        ui.set_min_size(egui::vec2(content_width, total));
        state.page = layout::page_at(&tops, viewport.min.y + layout::GAP);
        let origin = ui.max_rect().min;
        for (page, top) in tops.iter().enumerate() {
            let points = document.layout_size(page);
            let size = egui::vec2(points.x * zoom, points.y * zoom);
            if *top > viewport.max.y || top + size.y < viewport.min.y {
                continue;
            }
            let left = ((content_width - size.x) / 2.0).max(layout::GAP);
            let min = egui::pos2(origin.x + left, origin.y + top);
            let rect = egui::Rect::from_min_size(min, size);
            paint_page(ui, state, page, rect);
            let real = document.sizes.get(page).copied().unwrap_or(size);
            if let Some(scale) = layout::render_scale(real.x, real.y, zoom, ppp) {
                visible.push((page, scale));
            }
        }
    });
    visible
}

fn target_page(page: usize, count: usize, step: PageMove) -> usize {
    let last = count.saturating_sub(1);
    match step {
        PageMove::Previous => page.saturating_sub(1),
        PageMove::Next => page.saturating_add(1).min(last),
        PageMove::First => 0,
        PageMove::Last => last,
    }
}

/// A white page with its texture, stretched until a sharper one arrives.
fn paint_page(ui: &egui::Ui, state: &mut PdfState, page: usize, rect: egui::Rect) {
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::ZERO, egui::Color32::WHITE);
    if let Some((texture, _)) = state.texture(page) {
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        painter.image(texture, rect, uv, egui::Color32::WHITE);
    } else if let Some(error) = state.page_error(page) {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            error,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().error_fg_color,
        );
    }
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    painter.rect_stroke(
        rect,
        egui::CornerRadius::ZERO,
        stroke,
        egui::StrokeKind::Outside,
    );
}

/// The page a page key moves to from `page`.
#[cfg(test)]
pub(super) fn page_after(page: usize, count: usize, key: egui::Key) -> usize {
    let step = match key {
        egui::Key::PageUp => PageMove::Previous,
        egui::Key::Home => PageMove::First,
        egui::Key::End => PageMove::Last,
        _ => PageMove::Next,
    };
    target_page(page, count, step)
}
