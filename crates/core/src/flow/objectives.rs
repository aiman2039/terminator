//! Flow objectives: optional post-run verification checks declared as
//! `[[objectives]]` in a flow file. Objectives are never a lifecycle source
//! and never alter `RunStatus` or `StepStatus`.
use super::{
    FlowError, STATE_FILE,
    control::{RunError, alive, read_state},
    text_ok,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command, time::Duration};

/// File in a run folder locked around objective state updates.
const OBJECTIVES_LOCK: &str = "objectives.lock";

/// Most objectives in one flow.
pub const MAX_OBJECTIVES: usize = 32;
/// Hard timeout for one shell objective command.
const SHELL_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum length of a captured objective note, in bytes.
const MAX_NOTE_BYTES: usize = 512;
/// Maximum stdout/stderr bytes drained from a shell objective.
const PIPE_LIMIT: usize = 64 * 1024;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference."
)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// One declared objective in a flow file (`[[objectives]]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Objective {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual: bool,
}

/// Verification status of one objective in a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveStatus {
    #[default]
    Pending,
    Passed,
    Failed,
}

/// Runtime state of one objective recorded in `state.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectiveRun {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub manual: bool,
    #[serde(default)]
    pub status: ObjectiveStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<u64>,
}

impl ObjectiveRun {
    pub(super) fn from_objective(obj: &Objective) -> Self {
        Self {
            label: obj.label.clone(),
            command: obj.command.clone(),
            manual: obj.manual,
            status: ObjectiveStatus::Pending,
            note: None,
            checked_at: None,
        }
    }
}

/// Validate and normalize `[[objectives]]` entries from a flow draft.
pub(super) fn checked(raw: &[Objective]) -> Result<Vec<Objective>, FlowError> {
    if raw.len() > MAX_OBJECTIVES {
        return Err(FlowError::TooManyObjectives);
    }
    raw.iter()
        .enumerate()
        .map(|(i, obj)| check_one(i.saturating_add(1), obj))
        .collect()
}

fn check_one(index: usize, obj: &Objective) -> Result<Objective, FlowError> {
    let err = |problem: &str| FlowError::Objective {
        index,
        problem: problem.to_owned(),
    };
    let label = obj.label.trim();
    if !text_ok(label, false) {
        return Err(err("label is empty, too long or has a control character"));
    }
    let command = match &obj.command {
        Some(raw) => {
            let trimmed = raw.trim();
            if !text_ok(trimmed, false) {
                return Err(err("command is empty, too long or has a control character"));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    match (command.is_some(), obj.manual) {
        (true, true) => return Err(err("cannot set both command and manual = true")),
        (false, false) => return Err(err("must set either command or manual = true")),
        _ => {}
    }
    Ok(Objective {
        label: label.to_owned(),
        command,
        manual: obj.manual,
    })
}

/// Run a shell objective command in `cwd` with a strict 30-second timeout.
pub fn run_shell_objective(cwd: &Path, command: &str) -> (ObjectiveStatus, Option<String>) {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", command]).current_dir(cwd);
    let options = crate::process::CommandOptions {
        timeout: SHELL_TIMEOUT,
        input: None,
        stdout_limit: PIPE_LIMIT,
        stderr_limit: PIPE_LIMIT,
        accepted_exit_codes: None,
    };
    match crate::process::run_command(cmd, options) {
        Ok(output) if output.status.success() => {
            (ObjectiveStatus::Passed, clean_bytes(&output.stdout))
        }
        Ok(output) => {
            let note = clean_bytes(&output.stderr)
                .or_else(|| clean_bytes(&output.stdout))
                .or_else(|| Some(format!("exited with {}", output.status)));
            (ObjectiveStatus::Failed, note)
        }
        Err(error) => (ObjectiveStatus::Failed, clean_text(&error.to_string())),
    }
}

/// Verify objective `index` in `run_dir/state.json` and persist atomically.
pub fn verify_objective(
    run_dir: &Path,
    project_root: &Path,
    index: usize,
    manual_pass: Option<bool>,
) -> Result<ObjectiveRun, RunError> {
    if alive(run_dir) {
        return Err(RunError::Active);
    }
    let state = read_state(run_dir)?;
    let obj = state
        .objectives
        .get(index)
        .ok_or(RunError::UnknownObjective(index))?;
    let (status, note, checked_at) = if obj.manual {
        match manual_pass {
            Some(true) => (ObjectiveStatus::Passed, None, Some(crate::now())),
            Some(false) => (ObjectiveStatus::Failed, None, Some(crate::now())),
            None => (ObjectiveStatus::Pending, None, None),
        }
    } else {
        let command = obj.command.as_deref().map(str::trim).unwrap_or("");
        let (status, note) = if command.is_empty() {
            (
                ObjectiveStatus::Failed,
                Some("empty objective command".into()),
            )
        } else {
            run_shell_objective(project_root, command)
        };
        (status, note, Some(crate::now()))
    };
    let _lock = lock_objectives(run_dir)?;
    if alive(run_dir) {
        return Err(RunError::Active);
    }
    let mut state = read_state(run_dir)?;
    let obj = state
        .objectives
        .get_mut(index)
        .ok_or(RunError::UnknownObjective(index))?;
    obj.status = status;
    obj.note = note;
    obj.checked_at = checked_at;
    let updated = obj.clone();
    write_state(run_dir, &state)?;
    Ok(updated)
}

fn lock_objectives(run_dir: &Path) -> Result<std::fs::File, RunError> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(run_dir.join(OBJECTIVES_LOCK))?;
    file.lock()?;
    Ok(file)
}

fn write_state(run_dir: &Path, state: &super::RunState) -> Result<(), RunError> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|_| RunError::State)?;
    crate::atomic_write(&run_dir.join(STATE_FILE), &bytes)?;
    Ok(())
}

fn clean_bytes(bytes: &[u8]) -> Option<String> {
    clean_text(&String::from_utf8_lossy(bytes))
}

fn clean_text(text: &str) -> Option<String> {
    let line = crate::one_line(text);
    let mut out = String::new();
    for ch in line.chars().filter(|c| !c.is_control()) {
        if out.len().saturating_add(ch.len_utf8()) > MAX_NOTE_BYTES {
            break;
        }
        out.push(ch);
    }
    (!out.is_empty()).then_some(out)
}
