//! What's New: the status bar chip after an update, the page, and the
//! notes it cuts out of the bundled changelog.
use super::{Onboarding, VERSION};
use crate::*;

/// CHANGELOG.md as built into this binary.
pub(super) const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

/// Entries shown when the changelog has no section for this version.
pub(super) const NEWEST_ENTRIES: usize = 10;

/// What the page shows for one version.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Notes {
    pub(super) text: String,
    /// The changelog has a section for the version; else `text` is only
    /// the newest entries.
    pub(super) exact: bool,
}

/// The body of `## <version>` (also `## v<version>` or `## [<version>]`).
/// Without that section, the first [`NEWEST_ENTRIES`] entries of the first
/// section, which holds the newest changes (`## Unreleased`).
pub(super) fn changelog_notes(changelog: &str, version: &str) -> Notes {
    let sections = sections(changelog);
    let wanted = [
        version.to_owned(),
        format!("v{version}"),
        format!("[{version}]"),
    ];
    let section = sections.iter().find(|(title, _)| {
        let first = title.split_whitespace().next().unwrap_or_default();
        wanted.iter().any(|name| name == first)
    });
    match section {
        Some((_, body)) => Notes {
            text: body.trim().to_owned(),
            exact: true,
        },
        None => Notes {
            text: sections
                .first()
                .map_or_else(String::new, |(_, body)| newest_entries(body)),
            exact: false,
        },
    }
}

/// The first [`NEWEST_ENTRIES`] top-level `- ` entries of `body`.
fn newest_entries(body: &str) -> String {
    let mut entries = 0_usize;
    let kept: Vec<&str> = body
        .lines()
        .take_while(|line| {
            entries = entries.saturating_add(usize::from(line.starts_with("- ")));
            entries <= NEWEST_ENTRIES
        })
        .collect();
    kept.join("\n").trim().to_owned()
}

/// `(title, body)` for each `## ` heading.
fn sections(changelog: &str) -> Vec<(&str, String)> {
    let mut found: Vec<(&str, String)> = Vec::new();
    for line in changelog.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            found.push((title.trim(), String::new()));
        } else if let Some((_, body)) = found.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    found
}

impl App {
    /// This version ran before, or its chip was opened or closed.
    pub(super) fn mark_version_seen(&mut self) {
        self.preferences.last_seen_version = Some(VERSION.to_owned());
    }

    /// The app was updated and the user did not open or close the chip.
    /// Preferences that cannot be saved would show it on every start.
    pub(super) fn whats_new_pending(&self) -> bool {
        self.preferences_writable
            && self
                .preferences
                .last_seen_version
                .as_deref()
                .is_some_and(|seen| seen != VERSION)
    }

    /// Opens the page (chip or Find Action); the chip is done then.
    pub(crate) fn open_whats_new(&mut self) {
        self.mark_version_seen();
        self.show_center(CenterPage::WhatsNew);
    }

    /// "Updated to X · What's new" and its close button, painted from the
    /// right end of the status bar.
    pub(crate) fn whats_new_chip(&mut self, ui: &mut egui::Ui) {
        if !self.whats_new_pending() {
            return;
        }
        let close = appearance::sidebar_action(ui, "X", "Dismiss");
        let chip = appearance::icon_label_button(appearance::IconLabelButtonInput {
            ui,
            icon: "Info",
            label: &format!("Updated to {VERSION} · What's new"),
            height: appearance::TOOLBAR_BUTTON,
        })
        .on_hover_text("Show the changes in this version");
        #[cfg(feature = "test-support")]
        {
            diagnostics::record(ui.ctx(), "status-whats-new", chip.rect);
            diagnostics::record(ui.ctx(), "status-whats-new-close", close.rect);
        }
        if chip.clicked() {
            self.open_whats_new();
        } else if close.clicked() {
            self.mark_version_seen();
        }
    }

    /// The What's New page: this version's CHANGELOG.md notes.
    pub(crate) fn whats_new_center(&mut self, ui: &mut egui::Ui) {
        let style = appearance::CenterCardStyle::new(&self.theme);
        let Onboarding {
            notes, notes_cache, ..
        } = &mut self.onboarding;
        let notes = notes.get_or_insert_with(|| changelog_notes(CHANGELOG, VERSION));
        let cache = notes_cache;
        let (close, dismissed) = appearance::center_card(ui, style, |ui| {
            let mut close = false;
            ui.horizontal(|ui| {
                ui.heading(format!("What's New in {VERSION}"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = appearance::sidebar_action(ui, "X", "Close").clicked();
                });
            });
            if !notes.exact {
                ui.weak(
                    "The changelog has no section for this version. These are the newest changes.",
                );
            }
            ui.add_space(6.0);
            let footer = ui.spacing().interact_size.y + 12.0;
            egui::ScrollArea::vertical()
                .id_salt("whats-new-notes")
                .max_height((ui.available_height() - footer).max(80.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui_commonmark::CommonMarkViewer::new().show(ui, cache, &notes.text);
                });
            ui.add_space(6.0);
            appearance::footer_row(ui, |ui| {
                close |= appearance::primary_button(ui, "Close").clicked();
            });
            close
        });
        if close || dismissed {
            self.hide_center_overlay();
        }
    }
}
