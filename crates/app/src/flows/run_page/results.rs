//! Bounded previews of runner-owned results. All disk reads run on workers.
use super::*;
use std::{
    io::Read,
    sync::mpsc::{Receiver, TryRecvError, channel},
};
use terminator_core::flow::{
    Job,
    report::{self, RunEvent},
};

struct HistoryItem {
    dir: PathBuf,
    label: String,
}

fn history(data: &Path, project: &str, file: &str) -> Vec<HistoryItem> {
    control::run_folders(data)
        .into_iter()
        .filter_map(|(_, dir)| {
            let state = control::read_state(&dir).ok()?;
            if state.project != project || state.file != file {
                return None;
            }
            let run = Run::read(dir, state);
            let label = format!(
                "{}  ·  {}{}",
                control::run_name(&run.dir),
                status::run_chip(&run).0,
                run_duration(&run, terminator_core::now())
            );
            Some(HistoryItem {
                dir: run.dir,
                label,
            })
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Data {
    previews: HashMap<PathBuf, String>,
    events: Vec<RunEvent>,
    loading: Option<Receiver<Loaded>>,
    requested: Option<Vec<PathBuf>>,
    ended: bool,
    history: Option<Vec<HistoryItem>>,
    listing: Option<Receiver<Vec<HistoryItem>>>,
    error: Option<String>,
}

struct Loaded {
    previews: HashMap<PathBuf, String>,
    events: Vec<RunEvent>,
}

fn read_preview(file: &Path) -> Option<String> {
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(8192)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Use the directory and step ID to reconstruct the expected file name.
/// Unrelated paths in the state or reported by an agent stay text only.
fn result_files(run: &Run) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for (id, step) in &run.state.steps {
        if !super::super::files::plain_name(id) {
            continue;
        }
        let mut add = |job: &Job, index| {
            let path = Job::file(&run.dir, &control::racer_key(id, index), "md");
            if job.result.as_ref() == Some(&path) {
                files.push(path);
            }
        };
        if let Some(job) = &step.job {
            add(job, None);
        }
        for racer in &step.racers {
            if let Some(job) = &racer.job {
                add(job, Some(racer.index));
            }
        }
    }
    files
}

impl Data {
    pub(super) fn poll(&mut self, ctx: &egui::Context, run: &Run) {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(loaded) => {
                    self.events = loaded.events;
                    self.previews = loaded.previews;
                    self.loading = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("Could not read results.".into());
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
            }
        }
        let files = result_files(run);
        if self.requested.as_ref() == Some(&files) && self.ended == run.ended() {
            return;
        }
        self.requested = Some(files.clone());
        self.ended = run.ended();
        self.previews.clear();
        if files.is_empty() && !self.ended {
            return;
        }
        let dir = run.dir.clone();
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("flow-results".into())
            .spawn(move || {
                let previews = files
                    .into_iter()
                    .filter_map(|p| Some((p.clone(), read_preview(&p)?)))
                    .collect();
                let events = report::last_events(&dir, 50);
                let _ = tx.send(Loaded { previews, events });
            })
            .is_ok()
        {
            self.loading = Some(rx);
            ctx.request_repaint_after(Duration::from_millis(80));
        } else {
            self.error = Some("Could not read results.".into());
        }
    }

    pub(super) fn show_job(&self, ui: &mut egui::Ui, job: &Job, act: &mut Option<Act>) {
        let usage = job.usage_text();
        if !usage.is_empty() {
            ui.weak(usage);
        }
        if let Some(file) = &job.result {
            if let Some(text) = self.previews.get(file) {
                ui.label(text);
                if ui.link("Open full result").clicked() {
                    *act = Some(Act::OpenResult(file.clone()));
                }
            } else if self.loading.is_some() {
                ui.weak("Reading result…");
            } else {
                ui.weak("Result preview unavailable.");
            }
        }
    }

    fn load_history(&mut self, run: &Run) {
        let Some(data) = run.dir.parent().and_then(Path::parent).map(Path::to_owned) else {
            return;
        };
        let project = run.state.project.clone();
        let file = run.state.file.clone();
        self.history = None;
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("flow-history".into())
            .spawn(move || {
                let _ = tx.send(history(&data, &project, &file));
            })
            .is_ok()
        {
            self.listing = Some(rx);
        } else {
            self.error = Some("Could not list runs.".into());
        }
    }

    pub(super) fn activity_and_history(
        &mut self,
        ui: &mut egui::Ui,
        run: &Run,
        act: &mut Option<Act>,
    ) {
        if let Some(error) = &self.error {
            ui.weak(error);
        }
        if run.ended() {
            ui.collapsing("Activity", |ui| {
                for event in self.events.iter().rev() {
                    let step = event.step.as_deref().unwrap_or("Run");
                    let what = event.kind.replace('_', " ");
                    let ago = agent_presence::ago(event.at, terminator_core::now());
                    ui.label(format!("{ago}   {step} · {what}"));
                }
                if self.events.is_empty() {
                    ui.weak("No recorded events.");
                }
            });
        }
        if ui
            .link(if self.history.is_some() {
                "Hide run history"
            } else {
                "Run history"
            })
            .clicked()
            && self.listing.is_none()
        {
            if self.history.is_some() {
                self.history = None;
            } else {
                self.load_history(run);
            }
        }
        if let Some(rx) = &self.listing {
            match rx.try_recv() {
                Ok(list) => {
                    self.history = Some(list);
                    self.listing = None;
                }
                Err(TryRecvError::Empty) => {
                    ui.spinner();
                }
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("Could not list runs.".into());
                    self.listing = None;
                }
            }
        }
        if let Some(list) = &self.history {
            egui::ScrollArea::vertical()
                .id_salt("history")
                .max_height(180.0)
                .show_rows(ui, 24.0, list.len(), |ui, range| {
                    for HistoryItem { dir, label } in list.get(range).unwrap_or_default() {
                        if ui
                            .add(egui::Button::selectable(dir == &run.dir, label).truncate())
                            .on_hover_text(label)
                            .clicked()
                        {
                            *act = Some(Act::ViewRun(run.state.project.clone(), dir.clone()));
                        }
                    }
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminator_core::flow::{RunState, STATE_FILE, files};

    #[test]
    fn history_filters_by_project_and_flow_and_previews_are_bounded() {
        let project = super::super::super::tests::project_with_flows();
        let flow = files::load(project.path(), "build").unwrap();
        let data = tempfile::tempdir().unwrap();
        for (dir, project, file) in [
            ("wanted", "p", "build"),
            ("other", "p", "test"),
            ("elsewhere", "q", "build"),
        ] {
            let mut state = RunState::new(&flow, file, project);
            state.ended = true;
            let path = data.path().join(RUN_DIR).join(dir);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join(STATE_FILE), serde_json::to_vec(&state).unwrap()).unwrap();
        }
        let list = history(data.path(), "p", "build");
        assert_eq!(list.len(), 1);
        assert!(list[0].dir.ends_with("wanted"));
        let preview = data.path().join("preview.md");
        std::fs::write(&preview, "x".repeat(10000)).unwrap();
        assert_eq!(read_preview(&preview).unwrap().len(), 8192);
        assert!(read_preview(data.path()).is_none());
    }
}
