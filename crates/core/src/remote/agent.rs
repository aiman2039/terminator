//! User-selected, daemon-owned Mosh terminals. Only structured replies
//! from the specific worker and provider conversation can finish a turn.
use crate::{Paths, Request, Response, Session, rpc};
use serde::{Deserialize, Serialize};

pub const CAPABILITY: &str = "remote-agent-v1";

/// Only an uncertain delivery warrants another read of the original turn.
#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
pub enum CallError {
    #[error("Mosh session ended. Check the host before sending more work.")]
    Ended,
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Uncertain(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Codex,
    Claude,
}

impl Provider {
    #[must_use]
    pub fn from_command(command: &str) -> Option<Self> {
        [Self::Codex, Self::Claude]
            .into_iter()
            .find(|provider| provider.command() == command)
    }

    #[must_use]
    pub fn command(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum Action {
    Check,
    Preflight,
    Setup {
        provider: Provider,
    },
    Verify {
        challenge: String,
    },
    Run {
        target: Target,
        turn: String,
        prompt: String,
    },
    Poll {
        turn: String,
    },
}

/// A binding is approved for one run, never loaded from a flow file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub session: String,
    pub challenge: String,
    pub host: String,
    pub provider: Provider,
    pub folder: String,
    pub head: String,
    pub thread: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Connected,
    SettingUp,
    Started,
    Verifying,
    Ready,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub session: String,
    pub phase: Phase,
    pub provider: Option<Provider>,
    pub folder: String,
    pub head: String,
    /// Current commit of the isolated branch. The assignment pins the setup base.
    #[serde(default)]
    pub current_head: String,
    pub thread: String,
    pub challenge: String,
    pub reply: String,
    pub turn: String,
    pub result: String,
    pub error: String,
}

impl Report {
    #[must_use]
    pub fn verified(&self) -> bool {
        !self.thread.is_empty()
            && !self.challenge.is_empty()
            && self.reply == format!("PONG {}", self.challenge)
    }

    #[must_use]
    pub fn target(&self, session: &Session) -> Option<Target> {
        let remote = session.remote.as_ref()?;
        if !remote.agent
            || !session.lifecycle.live()
            || self.session != session.id
            || !self.verified()
            || !matches!(self.phase, Phase::Ready | Phase::Done)
        {
            return None;
        }
        Some(Target {
            challenge: self.challenge.clone(),
            session: session.id.clone(),
            host: remote.ssh.authority(),
            provider: self.provider?,
            folder: self.folder.clone(),
            head: self.head.clone(),
            thread: self.thread.clone(),
        })
    }
}

/// Blocking. An ambiguous failure must never cause a second submission.
pub fn call(paths: &Paths, session: &str, action: Action) -> Result<Report, String> {
    request(paths, session, action).map_err(|error| error.to_string())
}

pub fn request(paths: &Paths, session: &str, action: Action) -> Result<Report, CallError> {
    let request = Request::RemoteAgent {
        session: session.into(),
        action: Box::new(action),
    };
    match rpc(paths, request).map_err(|error| CallError::Uncertain(error.to_string()))? {
        Response::RemoteAgent(report) if report.session == session => Ok(*report),
        Response::RemoteAgentError(error) => Err(error),
        _ => Err(CallError::Refused("Unexpected remote agent reply".into())),
    }
}
