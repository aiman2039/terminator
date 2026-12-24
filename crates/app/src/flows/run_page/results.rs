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
    events_at: Option<Instant>,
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

fn regular_result(file: &Path) -> bool {
    let Some(jobs) = file.parent() else {
        return false;
    };
    jobs.file_name() == Some(terminator_core::flow::job::JOBS.as_ref())
        && jobs
            .parent()
            .is_some_and(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir()))
        && jobs.symlink_metadata().is_ok_and(|m| m.is_dir())
        && file.symlink_metadata().is_ok_and(|m| m.is_file())
}

pub(in crate::flows) fn remote_file(
    dir: &Path,
    turn: &terminator_core::flow::machines::Turn,
) -> Option<PathBuf> {
    let key = uuid::Uuid::parse_str(&turn.id).ok()?.to_string();
    let expected = Job::file(dir, &key, "md");
    (key == turn.id && turn.result.as_ref() == Some(&expected)).then_some(expected)
}

pub(in crate::flows) fn job_file(
    dir: &Path,
    step: &str,
    index: Option<u32>,
    job: &Job,
) -> Option<PathBuf> {
    let expected = Job::file(dir, &control::racer_key(step, index), "md");
    (super::super::files::plain_name(step) && job.result.as_ref() == Some(&expected))
        .then_some(expected)
}

impl App {
    /// Recheck on click, including files that changed since the preview.
    pub(in crate::flows) fn check_flow_result(&mut self, path: PathBuf) {
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("flow-open-result".into())
            .spawn(move || {
                let _ = tx.send(regular_result(&path).then_some(path));
            })
            .is_ok()
        {
            self.flows.open_result = Some((self.selected.clone(), rx));
        } else {
            self.error.set("Could not check the flow result.");
        }
    }

    pub(in crate::flows) fn poll_flow_result(&mut self, ctx: &egui::Context) {
        let Some((project, rx)) = &self.flows.open_result else {
            return;
        };
        let checked = match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Ok(Some(path)) if project == &self.selected => Some(path),
            _ => None,
        };
        self.flows.open_result = None;
        if let Some(path) = checked {
            self.open_file(crate::app::OpenFileInput {
                path,
                line: None,
                split: None,
                external: false,
            });
        } else {
            self.error.set("Flow result unavailable.");
        }
    }
}

fn read_preview(file: &Path) -> Option<String> {
    if !regular_result(file) {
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
        let mut add = |job: &Job, index| {
            if let Some(path) = job_file(&run.dir, id, index, job) {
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
        let live_due = !run.ended()
            && self
                .events_at
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(2));
        if self.requested.as_ref() == Some(&files) && self.ended == run.ended() && !live_due {
            return;
        }
        self.requested = Some(files.clone());
        self.ended = run.ended();
        self.events_at = Some(Instant::now());
        if files.is_empty() {
            self.previews.clear();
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
    fn remote_results_only_use_the_turn_file_inside_jobs() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path();
        let id = terminator_core::id();
        let path = Job::file(dir, &id, "md");
        let jobs = path.parent().unwrap();
        let other = dir.join("other.md");
        let mut turn = terminator_core::flow::machines::Turn {
            target: terminator_core::remote::agent::Target {
                model: None,
                transport: Default::default(),
                session: "s1".into(),
                host: "host".into(),
                folder: "/work".into(),
                provider: Default::default(),
                challenge: "challenge".into(),
                head: "base".into(),
                thread: "conversation".into(),
            },
            id,
            result: Some(other.clone()),
            last_report: None,
            unknown: false,
        };
        std::fs::write(&other, "other").unwrap();
        assert!(remote_file(dir, &turn).is_none());
        turn.result = Some(path.clone());
        assert_eq!(remote_file(dir, &turn).as_ref(), Some(&path));
        assert!(!regular_result(&path));
        turn.id = "../other".into();
        turn.result = Some(Job::file(dir, &turn.id, "md"));
        assert!(remote_file(dir, &turn).is_none());
        std::fs::create_dir(jobs).unwrap();
        std::fs::write(&path, "reply").unwrap();
        assert!(regular_result(&path));
        #[cfg(unix)]
        {
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&other, &path).unwrap();
            assert!(!regular_result(&path));
            let moved = dir.join("moved");
            std::fs::rename(jobs, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, jobs).unwrap();
            std::fs::write(jobs.join("real.md"), "answer").unwrap();
            assert!(!regular_result(&jobs.join("real.md")));
        }
    }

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
        let preview = Job::file(data.path(), "preview", "md");
        std::fs::create_dir(preview.parent().unwrap()).unwrap();
        std::fs::write(&preview, "x".repeat(10000)).unwrap();
        assert_eq!(read_preview(&preview).unwrap().len(), 8192);
        assert!(read_preview(data.path()).is_none());
    }
}
