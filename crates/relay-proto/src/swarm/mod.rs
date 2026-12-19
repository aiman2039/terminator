//! Agent Swarm board wire types and validation for iPhone relay (`remote-swarm-v1`).
//!
//! Read operations (`swarm_list`, `swarm_snapshot`, `swarm_read`) require `View`
//! or `Control` scope. Write operations (`swarm_decide`, `swarm_post`,
//! `swarm_unblock`, `swarm_stop`) require `Control` scope. No operation starts
//! a swarm, launches an agent, or creates a worktree from the phone.
use crate::app::PhoneOp;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// Capability advertised when the daemon serves Swarm boards to paired phones.
pub const CAPABILITY: &str = "remote-swarm-v1";

const MAX_ID: usize = 64;
/// Maximum bytes for a phone comment or decision answer.
pub const MAX_TEXT: usize = 4 * 1024;
/// Maximum tasks returned in one board detail response (fits 64 KiB frame budget).
pub const MAX_TASKS: usize = 128;
/// Maximum messages returned in one task thread response.
pub const MAX_MESSAGES: usize = 100;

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
        PhoneOp::SwarmSnapshot { board } | PhoneOp::SwarmStop { board } => check_id(board, "board"),
        PhoneOp::SwarmRead { board, task } => {
            check_id(board, "board")?;
            check_id(task, "task")
        }
        PhoneOp::SwarmDecide {
            board,
            task,
            answer,
        } => {
            check_id(board, "board")?;
            check_id(task, "task")?;
            *answer = clean_text(answer)?;
            Ok(())
        }
        PhoneOp::SwarmPost { board, task, text } => {
            check_id(board, "board")?;
            check_id(task, "task")?;
            *text = clean_text(text)?;
            Ok(())
        }
        PhoneOp::SwarmUnblock {
            board,
            task,
            answer,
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
}
