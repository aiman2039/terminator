//! Settings banner for a managed enterprise policy (`managed-policy-v1`).
//! Reads only the memory cache: no disk access on the paint path. The cache
//! is refreshed on startup and when Settings opens.
use crate::*;
use terminator_core::policy::EffectivePolicy;

impl App {
    pub(crate) fn managed_policy_banner(&mut self, ui: &mut egui::Ui) {
        let effective = EffectivePolicy::cached();
        if !effective.managed() {
            return;
        }
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.strong("Managed by your organization");
            if let Some(error) = &effective.error {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Managed policy is invalid and fails closed: {error}"),
                );
            }
            for line in effective.summary_lines() {
                ui.weak(line);
            }
        });
        ui.add_space(8.0);
    }
}
