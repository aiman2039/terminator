//! The start of a flow runner (`terminator-hook flow run`) as a detached
//! background process, with no terminal: it continues when the GUI
//! closes. The Flows tool window and the Agent track show the run from its
//! state files, and Cancel there stops it.
use std::path::{Path, PathBuf};
#[cfg(any(not(test), unix))]
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
#[cfg(any(not(test), unix))]
use terminator_core::flow::{RUN_DIR, STATE_FILE};

/// The folder in the data folder with the output of runners that did not
/// start a run.
#[cfg(any(not(test), unix))]
const LOGS: &str = "flow-logs";
/// How long a runner has to make its run folder.
#[cfg(any(not(test), unix))]
const START_WAIT: Duration = Duration::from_secs(15);
#[cfg(any(not(test), unix))]
const POLL: Duration = Duration::from_millis(100);

/// One runner to start: the helper program, its arguments, the project
/// folder and the name of the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Launch {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) root: PathBuf,
    pub(crate) run: String,
}

pub(super) struct Pending {
    pub(super) run: String,
    since: Instant,
    result: Option<Receiver<Result<(), String>>>,
}

impl Pending {
    pub(super) fn new(run: String, result: Receiver<Result<(), String>>) -> Self {
        Self {
            run,
            since: Instant::now(),
            result: Some(result),
        }
    }

    /// A successful spawn still waits for the first read of this exact run.
    pub(super) fn waiting(&mut self, runs: &[super::Run]) -> Result<bool, String> {
        if let Some(rx) = &self.result {
            match rx.try_recv() {
                Ok(Err(error)) => return Err(error),
                Ok(Ok(())) => self.result = None,
                Err(TryRecvError::Disconnected) => return Err("The flow launcher stopped.".into()),
                Err(TryRecvError::Empty) => {}
            }
        }
        if runs
            .iter()
            .any(|run| run.dir.file_name() == Some(self.run.as_ref()))
        {
            return Ok(false);
        }
        if self.since.elapsed() > Duration::from_secs(30) {
            return Err(format!("Could not read the state of run {}.", self.run));
        }
        Ok(true)
    }
}

/// The runner's arguments: the daemon's folders, the run name, the project
/// ID, the flow file name and one `--set NAME=VALUE` for each input value.
/// Each is one argument of the process: no shell reads them.
pub(crate) fn runner_args(
    (data, runtime): (&Path, &Path),
    (project, file, run): (&str, &str, &str),
    values: &[(String, String)],
) -> Vec<String> {
    let mut args = vec![
        "flow".to_owned(),
        "run".to_owned(),
        "--data-dir".to_owned(),
        data.to_string_lossy().into_owned(),
        "--runtime-dir".to_owned(),
        runtime.to_string_lossy().into_owned(),
        "--run".to_owned(),
        run.to_owned(),
    ];
    for (name, value) in values {
        args.push(format!("--set={name}={value}"));
    }
    args.extend(["--".to_owned(), project.to_owned(), file.to_owned()]);
    args
}

/// Starts the runner in its own session (the end of the GUI or of its
/// terminal does not reach it) and waits until its run folder has a state
/// file. A runner that ends before that gives the last line of its output
/// as the error (for example a flow file that is refused). Blocking. The
/// caller waits for the process that this gives, so it leaves no zombie.
#[cfg(any(not(test), unix))]
pub(crate) fn start(launch: &Launch, data: &Path) -> Result<Child, String> {
    let logs = data.join(LOGS);
    std::fs::create_dir_all(&logs).map_err(|error| error.to_string())?;
    let log = logs.join(format!("{}.log", launch.run));
    let output = std::fs::File::create(&log).map_err(|error| error.to_string())?;
    let errors = output.try_clone().map_err(|error| error.to_string())?;
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .current_dir(&launch.root)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(errors)
        // The runner is no terminal session of a GUI that a terminal started.
        .env_remove("TERMINATOR_SESSION_ID")
        .env_remove("TERMINATOR_SESSION_TOKEN");
    terminator_sys::detach_session(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let state = data.join(RUN_DIR).join(&launch.run).join(STATE_FILE);
    let begin = Instant::now();
    while begin.elapsed() < START_WAIT {
        if state.exists() {
            let _ = std::fs::remove_file(&log);
            return Ok(child);
        }
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        std::thread::sleep(POLL);
    }
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    Err(line.map_or_else(
        || "The flow runner did not start".to_owned(),
        |line| terminator_core::one_line(line.trim_start_matches("Error: ")),
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(data: &Path, script: &str) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            root: data.into(),
            run: "r".into(),
        }
    }

    #[test]
    fn runner_that_makes_its_run_folder_started() {
        let data = tempfile::tempdir().expect("data");
        let script = format!("mkdir -p {RUN_DIR}/r && touch {RUN_DIR}/r/{STATE_FILE}");
        let mut child = start(&shell(data.path(), &script), data.path()).expect("started");
        assert!(child.wait().expect("end").success());
        assert!(!data.path().join(LOGS).join("r.log").exists());
    }

    #[test]
    fn runner_that_ends_before_its_run_gives_its_last_line_as_the_error() {
        let data = tempfile::tempdir().expect("data");
        let script = "echo first; echo 'Error: The flow file is refused' >&2; exit 1";
        let error = start(&shell(data.path(), script), data.path()).expect_err("no run");
        assert_eq!(error, "The flow file is refused");
    }
}
