//! Agent Swarm board wire types and validation for iPhone relay (`remote-swarm-v1`).
//!
//! Read operations (`swarm_list`, `swarm_snapshot`, `swarm_changes`,
//! `swarm_read`) require `View`
//! or `Control` scope. Write operations (`swarm_decide`, `swarm_post`,
//! `swarm_unblock`, `swarm_stop`) require `Control` scope. No operation starts
//! a swarm, launches an agent, or creates a worktree from the phone.
use crate::app::PhoneOp;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// Capability advertised when the daemon serves Swarm boards to paired phones.
pub const CAPABILITY: &str = "remote-swarm-v1";
/// Every swarm write carries a fresh device signature (Face ID on the
/// iPhone) over the Noise session, the operation, its target (with the
/// SHA-256 of any answer or comment) and a growing counter. See [`write_auth`].
pub const AUTH_CAPABILITY: &str = "remote-swarm-auth-v1";

const MAX_ID: usize = 64;
/// Maximum bytes for a phone comment or decision answer.
pub const MAX_TEXT: usize = 4 * 1024;
/// Maximum tasks returned in one board detail response (fits 64 KiB frame budget).
pub const MAX_TASKS: usize = 128;
/// Maximum messages returned in one task thread response.
pub const MAX_MESSAGES: usize = 100;
/// Maximum characters of a task's `activity` line.
pub const MAX_ACTIVITY: usize = 160;

/// Summary of one swarm board in `swarm_list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmBoardSummary {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub status: String,
    pub ready: usize,
    pub claimed: usize,
    pub blocked: usize,
    pub done: usize,
    pub failed: usize,
    pub decisions_waiting: usize,
    pub created_at: u64,
    /// All tasks on the board (older daemons omit it).
    #[serde(default)]
    pub total: usize,
}

/// One task on a swarm board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmTask {
    pub key: String,
    pub channel: String,
    pub role: String,
    pub brief: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub created_by: String,
    pub updated_at: u64,
    /// Latest non-system thread message, one line, at most [`MAX_ACTIVITY`] chars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// Blocked task only: the recommended answer parsed from its question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation: Option<String>,
    /// Blocked task only: two or more answer options parsed from its question.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// One ordered message in a task thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmMessage {
    pub id: i64,
    pub author: String,
    pub body: String,
    pub created_at: u64,
}

/// Full board detail returned by `swarm_snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmBoardDetail {
    pub id: String,
    pub name: String,
    pub goal: String,
    pub project_id: String,
    pub status: String,
    pub max_workers: u32,
    pub auto_worktree: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_session: Option<String>,
    /// Effective device scope (`view` or `control`).
    pub scope: String,
    pub tasks: Vec<SwarmTask>,
    /// Largest task `updated_at` (seconds); pass as `since` to `swarm_changes`.
    #[serde(default)]
    pub revision: u64,
    /// Tasks were left out so the reply fits one relay frame.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// Tasks changed after `since`, returned by `swarm_changes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmChanges {
    pub board: String,
    pub status: String,
    /// Largest task `updated_at` on the board.
    pub revision: u64,
    /// All tasks on the board.
    pub total: usize,
    /// Tasks with `updated_at > since`, at most [`MAX_TASKS`].
    pub tasks: Vec<SwarmTask>,
    /// More than [`MAX_TASKS`] changed, or tasks were left out so the reply
    /// fits one relay frame; read `swarm_snapshot` instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// One task and its ordered message thread returned by `swarm_read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmThread {
    pub task: SwarmTask,
    pub messages: Vec<SwarmMessage>,
}

fn check_id(value: &str, what: &str) -> Result<()> {
    let ok = !value.is_empty()
        && value.len() <= MAX_ID
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok {
        return Err(Error::Invalid(format!("bad {what}")));
    }
    Ok(())
}

/// Removes control and invisible/BiDi characters (except newline), enforces non-empty and `MAX_TEXT`.
pub fn clean_text(raw: &str) -> Result<String> {
    let clean: String = raw
        .chars()
        .filter(|&c| (!c.is_control() && !crate::text::is_invisible(c)) || c == '\n')
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid("empty text".into()));
    }
    if trimmed.len() > MAX_TEXT {
        return Err(Error::TooLarge);
    }
    Ok(trimmed.to_owned())
}

/// Validates and sanitizes swarm operations inside [`PhoneRequest::validated`].
pub fn validate(op: &mut PhoneOp) -> Result<()> {
    match op {
        PhoneOp::SwarmList => Ok(()),
        PhoneOp::SwarmSnapshot { board }
        | PhoneOp::SwarmStop { board, .. }
        | PhoneOp::SwarmChanges { board, .. } => check_id(board, "board"),
        PhoneOp::SwarmRead { board, task } => {
            check_id(board, "board")?;
            check_id(task, "task")
        }
        PhoneOp::SwarmDecide {
            board,
            task,
            answer,
            ..
        } => {
            check_id(board, "board")?;
            check_id(task, "task")?;
            *answer = clean_text(answer)?;
            Ok(())
        }
        PhoneOp::SwarmPost {
            board, task, text, ..
        } => {
            check_id(board, "board")?;
            check_id(task, "task")?;
            *text = clean_text(text)?;
            Ok(())
        }
        PhoneOp::SwarmUnblock {
            board,
            task,
            answer,
            ..
        } => {
            check_id(board, "board")?;
            check_id(task, "task")?;
            if let Some(raw) = answer.take() {
                *answer = Some(clean_text(&raw)?);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::PhoneRequest;

    #[test]
    fn swarm_requests_validate_ids_and_clean_text() {
        let req = PhoneRequest {
            id: 1,
            op: PhoneOp::SwarmDecide {
                board: "swarm-1".into(),
                task: "ship-limit".into(),
                answer: "Use 100 rpm\u{0007}\nConfirmed".into(),
                auth: "sig".into(),
                open_ctr: 7,
            },
        };
        let encoded = req.encode().ok();
        assert!(encoded.is_some());
        let decoded = encoded.and_then(|bytes| PhoneRequest::decode(&bytes).ok());
        assert_eq!(
            decoded,
            Some(PhoneRequest {
                id: 1,
                op: PhoneOp::SwarmDecide {
                    board: "swarm-1".into(),
                    task: "ship-limit".into(),
                    answer: "Use 100 rpm\nConfirmed".into(),
                    auth: "sig".into(),
                    open_ctr: 7,
                },
            })
        );

        let bad = PhoneRequest {
            id: 2,
            op: PhoneOp::SwarmSnapshot {
                board: "../escape".into(),
            },
        };
        assert!(bad.validated().is_err());
    }

    #[test]
    fn swarm_writes_sign_their_operation_and_target() {
        let old_phone = br#"{"id":1,"op":"swarm_stop","board":"b1"}"#;
        let decoded = PhoneRequest::decode(old_phone).unwrap();
        let unsigned = write_auth(&decoded.op).unwrap();
        assert!(
            unsigned.auth.is_empty(),
            "an older phone sends no signature"
        );
        let decide = PhoneOp::SwarmDecide {
            board: "b1".into(),
            task: "t1".into(),
            answer: "ship".into(),
            auth: "sig".into(),
            open_ctr: 3,
        };
        let signed = write_auth(&decide).unwrap();
        let ship = "b1/t1#e5d5b971139eefeb36d6edb9938fa246740c90da2003626487eb2d5d9646aec6";
        assert_eq!(
            (signed.kind, signed.target.as_str()),
            ("swarm_decide", ship)
        );
        let open = signed.open_auth();
        assert_eq!(
            (open.kind, open.session, open.open_ctr),
            ("swarm_decide", ship, 3)
        );
        // Other text signs another target.
        let other = PhoneOp::SwarmDecide {
            board: "b1".into(),
            task: "t1".into(),
            answer: "hold".into(),
            auth: "sig".into(),
            open_ctr: 3,
        };
        assert_ne!(write_auth(&other).unwrap().target, ship);
        let bare = PhoneOp::SwarmUnblock {
            board: "b1".into(),
            task: "t1".into(),
            answer: None,
            auth: "sig".into(),
            open_ctr: 4,
        };
        assert_eq!(write_auth(&bare).unwrap().target, "b1/t1");
        assert_eq!(open.mode, crate::term::Mode::Control);
        assert!(
            write_auth(&PhoneOp::SwarmRead {
                board: "b1".into(),
                task: "t1".into(),
            })
            .is_none()
        );
    }

    #[test]
    fn swarm_changes_round_trips_and_defaults_since() {
        let req = PhoneRequest {
            id: 3,
            op: PhoneOp::SwarmChanges {
                board: "swarm-1".into(),
                since: 1_700_000_000,
            },
        };
        let bytes = req.clone().encode().unwrap_or_default();
        let text = String::from_utf8(bytes.clone()).unwrap_or_default();
        assert!(text.contains(r#""op":"swarm_changes""#), "{text}");
        assert!(text.contains(r#""since":1700000000"#), "{text}");
        assert_eq!(PhoneRequest::decode(&bytes).ok(), Some(req));

        let no_since = br#"{"id":4,"op":"swarm_changes","board":"swarm-1"}"#;
        assert_eq!(
            PhoneRequest::decode(no_since).ok().map(|r| r.op),
            Some(PhoneOp::SwarmChanges {
                board: "swarm-1".into(),
                since: 0
            })
        );
        let bad = br#"{"id":5,"op":"swarm_changes","board":"../x","since":1}"#;
        assert!(PhoneRequest::decode(bad).is_err());
    }

    #[test]
    fn new_task_and_board_fields_are_optional_on_the_wire() {
        let old_task = r#"{"key":"t","channel":"work","role":"worker","brief":"b",
            "state":"ready","created_by":"lead","updated_at":5}"#;
        let task: Option<SwarmTask> = serde_json::from_str(old_task).ok();
        assert_eq!(task.as_ref().map(|t| t.activity.is_none()), Some(true));
        assert_eq!(task.as_ref().map(|t| t.options.is_empty()), Some(true));

        let old_summary = r#"{"id":"s","name":"n","project_id":"p","status":"running",
            "ready":1,"claimed":0,"blocked":0,"done":2,"failed":0,"decisions_waiting":0,
            "created_at":1}"#;
        let summary: Option<SwarmBoardSummary> = serde_json::from_str(old_summary).ok();
        assert_eq!(summary.map(|s| s.total), Some(0));

        let Some(mut task) = task else { return };
        task.activity = Some("Plan: add tests".into());
        task.recommendation = Some("Yes".into());
        task.options = vec!["Yes".into(), "No".into()];
        let json = serde_json::to_string(&task).unwrap_or_default();
        assert!(json.contains(r#""activity":"Plan: add tests""#), "{json}");
        assert!(json.contains(r#""recommendation":"Yes""#), "{json}");
        assert!(json.contains(r#""options":["Yes","No"]"#), "{json}");
    }
}

/// What one swarm write signs: [`crate::term::OpenAuth`] with `kind` the
/// operation name (`swarm_decide`, `swarm_post`, `swarm_unblock`,
/// `swarm_stop`), `session` the target, mode `control` and the phone's
/// growing open counter. The target is `board/task#<hex SHA-256 of the
/// answer or comment>` (`board/task` for an unblock without answer, `board`
/// for stop), so a signature never covers different text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteAuth<'a> {
    pub kind: &'static str,
    pub target: String,
    pub auth: &'a str,
    pub open_ctr: u64,
}

impl WriteAuth<'_> {
    #[must_use]
    pub fn open_auth(&self) -> crate::term::OpenAuth<'_> {
        crate::term::OpenAuth {
            kind: self.kind,
            session: &self.target,
            mode: crate::term::Mode::Control,
            open_ctr: self.open_ctr,
        }
    }
}

/// The signature fields of a swarm write; `None` for reads and other ops.
#[must_use]
pub fn write_auth(op: &PhoneOp) -> Option<WriteAuth<'_>> {
    let (kind, target, auth, open_ctr) = match op {
        PhoneOp::SwarmDecide {
            board,
            task,
            answer,
            auth,
            open_ctr,
        } => (
            "swarm_decide",
            text_target(board, task, Some(answer)),
            auth,
            open_ctr,
        ),
        PhoneOp::SwarmPost {
            board,
            task,
            text,
            auth,
            open_ctr,
        } => (
            "swarm_post",
            text_target(board, task, Some(text)),
            auth,
            open_ctr,
        ),
        PhoneOp::SwarmUnblock {
            board,
            task,
            answer,
            auth,
            open_ctr,
        } => (
            "swarm_unblock",
            text_target(board, task, answer.as_deref()),
            auth,
            open_ctr,
        ),
        PhoneOp::SwarmStop {
            board,
            auth,
            open_ctr,
        } => ("swarm_stop", board.clone(), auth, open_ctr),
        _ => return None,
    };
    Some(WriteAuth {
        kind,
        target,
        auth,
        open_ctr: *open_ctr,
    })
}

/// `board/task`, plus `#` and the lowercase hex SHA-256 of `text`.
fn text_target(board: &str, task: &str, text: Option<&str>) -> String {
    use std::fmt::Write as _;
    let mut target = format!("{board}/{task}");
    if let Some(text) = text {
        target.push('#');
        for byte in crate::keys::sha256(text.as_bytes()) {
            let _ = write!(target, "{byte:02x}");
        }
    }
    target
}
