//! Read-only project review for the iPhone app (`remote-review-v1`).
//!
//! No operation writes a file, the index, a ref or any Git state. Paths are
//! project-relative, commit ids are verified hex, and every result is
//! bounded so one answer fits the relay frame limit.

use crate::app::PhoneOp;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The daemon serves read-only project review to paired phones.
pub const CAPABILITY: &str = "remote-review-v1";
/// File reads in review need a fresh device-key Face ID signature.
pub const AUTH_CAPABILITY: &str = "remote-review-auth-v1";
/// Longest project-relative or absolute file path.
pub const MAX_PATH: usize = 4096;
/// Longest file search text.
pub const MAX_QUERY: usize = 200;
/// Largest preview, diff, blame or commit text. A relay data frame holds
/// about 64 KiB before JSON escaping, so one answer stays below that.
pub const MAX_TEXT: usize = 24 * 1024;
/// Largest image preview before base64.
pub const MAX_IMAGE_BYTES: usize = 24 * 1024;
/// Most file rows in one list.
pub const MAX_FILES: usize = 300;
/// Most file search matches.
pub const MAX_SEARCH: usize = 100;
/// Most history entries for one file.
pub const MAX_HISTORY: usize = 50;
/// Most blame lines.
pub const MAX_BLAME_LINES: usize = 600;
/// Most changed files in one commit view.
pub const MAX_COMMIT_FILES: usize = 100;
/// Longest blame or diff line kept in one answer.
pub const MAX_LINE: usize = 400;
/// Longest path kept in one result row.
pub const MAX_RESULT_PATH: usize = 512;
/// Most PR/issue chips in one summary or commit.
pub const MAX_CHIPS: usize = 5;
/// Longest commit hash accepted.
pub const MAX_HASH: usize = 64;

/// Which changes the phone asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Unstaged,
    Staged,
    Branch,
}

impl Scope {
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::Unstaged => "unstaged",
            Self::Staged => "staged",
            Self::Branch => "branch",
        }
    }
}

/// One changed path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// Two-letter porcelain status (` M`, `M `, `??`, `UU`).
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<u32>,
}

/// A known pull request or issue chip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chip {
    /// `pr`, `mr` or `issue`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// Project review summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub project: String,
    pub name: String,
    #[serde(default)]
    pub remote: bool,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default)]
    pub unstaged: u32,
    #[serde(default)]
    pub staged: u32,
    #[serde(default)]
    pub branch_changes: u32,
    #[serde(default)]
    pub chips: Vec<Chip>,
}

/// One directory entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeEntry {
    pub name: String,
    pub path: String,
    pub directory: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

/// A read-only text or binary preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub path: String,
    pub text: String,
    pub binary: bool,
    pub truncated: bool,
    pub bytes: u64,
    /// Small images only: base64 bytes and their image media type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The full commit hash the file was read at; absent for the working
    /// tree file (and from daemons that do not read files at a commit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
}

/// One commit that touched a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub hash: String,
    pub short: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

/// One blamed line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlameLine {
    /// 1-based line number.
    pub line: u32,
    pub hash: String,
    pub short: String,
    pub author: String,
    pub date: String,
    pub summary: String,
    pub text: String,
    #[serde(default)]
    pub uncommitted: bool,
}

/// One commit view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitDetail {
    pub hash: String,
    pub short: String,
    pub author: String,
    pub email: String,
    pub date: String,
    pub subject: String,
    pub message: String,
    pub files: Vec<Change>,
    pub unified: String,
    pub truncated: bool,
    #[serde(default)]
    pub chips: Vec<Chip>,
}

/// Result of one review operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Payload {
    Summary {
        summary: Summary,
    },
    Changes {
        scope: Scope,
        changes: Vec<Change>,
        #[serde(default)]
        truncated: bool,
    },
    Diff {
        path: String,
        scope: Scope,
        unified: String,
        #[serde(default)]
        truncated: bool,
        #[serde(default)]
        binary: bool,
        #[serde(default)]
        added: u32,
        #[serde(default)]
        deleted: u32,
    },
    Tree {
        path: String,
        entries: Vec<TreeEntry>,
        #[serde(default)]
        truncated: bool,
    },
    Search {
        query: String,
        paths: Vec<String>,
        #[serde(default)]
        truncated: bool,
    },
    Preview {
        preview: Preview,
    },
    History {
        path: String,
        commits: Vec<HistoryEntry>,
        #[serde(default)]
        truncated: bool,
    },
    Blame {
        path: String,
        lines: Vec<BlameLine>,
        #[serde(default)]
        truncated: bool,
    },
    Commit {
        commit: CommitDetail,
    },
}

/// Checks a project-relative path. Empty is allowed only when `allow_empty`.
pub fn check_path(path: &str, allow_empty: bool) -> Result<()> {
    if path.is_empty() {
        return if allow_empty {
            Ok(())
        } else {
            Err(Error::Invalid("bad path".into()))
        };
    }
    let valid = path.len() <= MAX_PATH
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| part == ".." || part == ".");
    if !valid {
        return Err(Error::Invalid("bad path".into()));
    }
    Ok(())
}

/// Checks a file search query.
pub fn check_query(query: &str) -> Result<()> {
    let valid = !query.trim().is_empty()
        && !query.starts_with('-')
        && query.len() <= MAX_QUERY
        && !query.chars().any(char::is_control);
    if !valid {
        return Err(Error::Invalid("bad query".into()));
    }
    Ok(())
}

/// Checks a commit hash or prefix: ASCII hex, 4 to 64 characters.
pub fn check_hash(hash: &str) -> Result<()> {
    let valid = (4..=MAX_HASH).contains(&hash.len())
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !valid {
        return Err(Error::Invalid("bad hash".into()));
    }
    Ok(())
}

/// Checks a full commit hash for a file read at a commit: exactly 40
/// (SHA-1) or 64 (SHA-256) lowercase hex characters. Empty is allowed and
/// means the working tree file.
pub fn check_rev(rev: &str) -> Result<()> {
    if rev.is_empty() || is_full_hash(rev) {
        Ok(())
    } else {
        Err(Error::Invalid("bad rev".into()))
    }
}

/// True for a full lowercase hex commit hash (40 or 64 characters).
#[must_use]
pub fn is_full_hash(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn check_auth(auth: &str) -> Result<()> {
    if !auth.is_empty() {
        crate::term::check_id(auth, "auth")?;
    }
    Ok(())
}

/// Validates the fields of one review operation; other operations pass.
pub fn validate(op: &PhoneOp) -> Result<()> {
    let check_project = |project: &str| crate::term::check_id(project, "project");
    match op {
        PhoneOp::ReviewSummary { project } => check_project(project)?,
        PhoneOp::ReviewChanges { project, .. } => check_project(project)?,
        PhoneOp::ReviewDiff {
            project,
            path,
            auth,
            ..
        } => {
            check_project(project)?;
            check_path(path, false)?;
            check_auth(auth)?;
        }
        PhoneOp::ReviewTree {
            project,
            path,
            auth,
            ..
        } => {
            check_project(project)?;
            check_path(path, true)?;
            check_auth(auth)?;
        }
        PhoneOp::ReviewSearch { project, query } => {
            check_project(project)?;
            check_query(query)?;
        }
        PhoneOp::ReviewPreview {
            project,
            path,
            rev,
            auth,
            ..
        } => {
            check_project(project)?;
            check_path(path, false)?;
            check_rev(rev)?;
            check_auth(auth)?;
        }
        PhoneOp::ReviewHistory {
            project,
            path,
            auth,
            ..
        }
        | PhoneOp::ReviewBlame {
            project,
            path,
            auth,
            ..
        } => {
            check_project(project)?;
            check_path(path, false)?;
            check_auth(auth)?;
        }
        PhoneOp::ReviewCommit {
            project,
            hash,
            auth,
            ..
        } => {
            check_project(project)?;
            check_hash(hash)?;
            check_auth(auth)?;
        }
        PhoneOp::ReviewCancel { request } if *request == 0 => {
            return Err(Error::Invalid("bad request".into()));
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests;
