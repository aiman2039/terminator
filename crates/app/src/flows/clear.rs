//! Count every ended run before confirmation, including older runs outside
//! the panel's read limit. Never expand the selection after confirmation.
use super::panel::Act;
use crate::*;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use terminator_core::flow::control;

pub(super) struct Clear {
    project: String,
    reading: Receiver<Vec<PathBuf>>,
    dirs: Option<Vec<PathBuf>>,
}

impl App {
    #[cfg(test)]
    pub(super) fn wait_clear_list(&mut self) {
        let clear = self.flows.confirm_clear.as_mut().expect("counting runs");
        clear.dirs = Some(
            clear
                .reading
                .recv_timeout(Duration::from_secs(10))
                .expect("ended runs"),
        );
    }

    pub(super) fn prepare_clear_runs(&mut self) {
        let Some(project) = self.selected.clone() else {
            return;
        };
        let data = self.paths.data.clone();
        let (sender, reading) = channel();
        let id = project.clone();
        if std::thread::Builder::new()
            .name("flow-clear-list".into())
            .spawn(move || {
                let _ = sender.send(control::all_ended_runs(&data, &id));
            })
            .is_err()
        {
            self.error.set("Could not read ended runs.");
            return;
        }
        self.flows.confirm_clear = Some(Clear {
            project,
            reading,
            dirs: None,
        });
    }

    pub(super) fn confirm_clear_runs(&mut self, ctx: &egui::Context, act: &mut Option<Act>) {
        let Some(clear) = &mut self.flows.confirm_clear else {
            return;
        };
        if self.selected.as_ref() != Some(&clear.project) {
            *act = Some(Act::KeepRuns);
            return;
        }
        if clear.dirs.is_none() {
            match clear.reading.try_recv() {
                Ok(dirs) if dirs.is_empty() => {
                    self.info = Some("No ended runs to delete.".into());
                    *act = Some(Act::KeepRuns);
                    return;
                }
                Ok(dirs) => clear.dirs = Some(dirs),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    self.error.set("Could not read ended runs.");
                    *act = Some(Act::KeepRuns);
                    return;
                }
            }
        }
        let window = self.popups.window(ctx, "Clear ended runs?");
        let runs = appearance::count_noun(clear.dirs.as_ref().map_or(0, Vec::len), "ended run");
        let dialog = appearance::Confirm::new(
            format!("Permanently delete {runs}?"),
            "This deletes the run folders and saved results. Terminals stay open.",
        )
        .cancel(appearance::ConfirmButton::new("Keep"))
        .destructive(appearance::ConfirmButton::new("Delete"));
        match appearance::confirm(ctx, window, dialog, |_| {}) {
            Some(appearance::ConfirmAnswer::Destructive) => *act = Some(Act::Clear),
            Some(_) => *act = Some(Act::KeepRuns),
            None => {}
        }
    }

    pub(super) fn delete_confirmed_runs(&mut self) {
        if let Some(clear) = self.flows.confirm_clear.take()
            && self.selected.as_ref() == Some(&clear.project)
            && let Some(dirs) = clear.dirs
        {
            self.remove_flow_runs(dirs);
        }
    }
}
