//! User-selected, daemon-owned remote agent terminals. Only structured
//! replies from the specific worker and provider conversation can finish a
//! turn.
use crate::{Paths, Request, Response, Session, rpc};
use serde::{Deserialize, Serialize};

pub const CAPABILITY: &str = "remote-agent-v1";
/// [`Transport::Ssh`], a model in [`Action::Setup`], and [`Action::Poll`]
/// after an OpenSSH terminal lost its connection.
pub const SSH_CAPABILITY: &str = "remote-agent-ssh-v1";

/// More than one agent per saved host ([`CreateRequest::another`]) and
/// [`Report::dirty`].
pub const POOL_CAPABILITY: &str = "remote-agent-pool-v1";
/// How the worker's error starts when it does not know a turn: the turn did
/// not arrive, or its result is gone.
pub const UNKNOWN_TURN: &str = "Unknown turn.";

/// What carries the agent's terminal. The structured requests always use
/// OpenSSH.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// The only transport of older records and daemons.
    #[default]
    Mosh,
    /// Also reaches a host behind ProxyJump or ProxyCommand.
    Ssh,
}

impl Transport {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Mosh => "Mosh",
            Self::Ssh => "SSH",
        }
    }

    /// For `skip_serializing_if`: older readers know only Mosh.
    #[must_use]
    pub fn is_mosh(&self) -> bool {
        *self == Self::Mosh
    }
}

/// Opens an agent terminal on a saved SSH host.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateRequest {
    pub project: String,
    /// [`Transport::Ssh`] only with [`SSH_CAPABILITY`]: an older daemon
    /// ignores it and would open Mosh.
    #[serde(default, skip_serializing_if = "Transport::is_mosh")]
    pub transport: Transport,
    /// Opens one more agent although the host has one. Only with
    /// [`POOL_CAPABILITY`]: an older daemon returns the present agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub another: bool,
}

/// Only an uncertain delivery warrants another read of the original turn.
#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
pub enum CallError {
    #[error("The remote agent session ended. Check the host before sending more work.")]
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
        /// `None` uses the agent's own settings on the host. The worker
        /// passes it to every call of this agent (`remote-agent-ssh-v1`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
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

impl Action {
    /// Starts nothing on the host, so a second attempt is safe.
    #[must_use]
    pub fn read_only(&self) -> bool {
        matches!(self, Self::Check | Self::Preflight | Self::Poll { .. })
    }
}

/// A binding is approved for one run, never loaded from a flow file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub session: String,
    pub challenge: String,
    pub host: String,
    pub provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Transport::is_mosh")]
    pub transport: Transport,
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
    /// The model that the worker passes to the agent. It is not proof of
    /// the model that answered.
    #[serde(default)]
    pub model: Option<String>,
    pub folder: String,
    pub head: String,
    /// Current commit of the isolated branch. The assignment pins the setup base.
    #[serde(default)]
    pub current_head: String,
    /// The last turn left changes that are not in a commit. `None`: not known.
    #[serde(default)]
    pub dirty: Option<bool>,
    pub thread: String,
    pub challenge: String,
    pub reply: String,
    pub turn: String,
    pub result: String,
    pub error: String,
}

impl Target {
    /// The branch that Start made for this agent on its host.
    #[must_use]
    pub fn branch(&self) -> String {
        format!("terminator/{}", self.session)
    }
}

/// Text from a remote agent for the user or for a prompt: no control, BiDi or
/// invisible characters except line breaks, and at most `max` characters.
/// Returns whether text was cut.
#[must_use]
pub fn clean_text(text: &str, max: usize) -> (String, bool) {
    let clean = text
        .replace('\t', "    ")
        .lines()
        .map(terminator_relay_proto::text::remove_control_and_invisible)
        .collect::<Vec<_>>()
        .join("\n");
    let clean = clean.trim();
    let cut = clean.chars().count() > max;
    (clean.chars().take(max).collect(), cut)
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
            model: self.model.clone(),
            transport: remote.transport,
            folder: self.folder.clone(),
            head: self.head.clone(),
            thread: self.thread.clone(),
        })
    }
}

/// An agent terminal that OpenSSH itself ended. Its worker finishes the
/// turn that ran and keeps the result for a time, so the daemon keeps the
/// record for [`Action::Poll`] only. Nothing connects again by itself.
#[must_use]
pub fn connection_lost(session: &Session) -> bool {
    session
        .remote
        .as_ref()
        .is_some_and(|remote| remote.agent && remote.transport == Transport::Ssh)
        && !session.lifecycle.live()
        && session.exit_code == Some(super::reconnect::SSH_ERROR_EXIT)
}

/// `error` as OpenSSH and its proxy wrote it, and what to do when the
/// proxy is Teleport's `tsh`. `resolved` is the output of `ssh -G`.
/// Terminator never runs `tsh login`.
#[must_use]
pub fn connect_error(error: &str, resolved: &str) -> String {
    let error = error.trim();
    let program = |word: &str| {
        let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
        matches!(name, "tsh" | "tsh.exe")
    };
    let teleport = resolved.lines().any(|line| {
        line.strip_prefix("proxycommand ").is_some_and(|command| {
            command
                .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\''))
                .any(program)
        })
    });
    if teleport || error.contains("tsh login") {
        format!(
            "{error}\nThis host uses Teleport. If its login expired, run tsh login in a terminal, then connect again."
        )
    } else {
        error.to_owned()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_records_stay_on_mosh_without_a_model() {
        let old = r#"{"session":"s","challenge":"c","host":"h","provider":"codex","folder":"/w","head":"a","thread":"t"}"#;
        let mut target: Target = serde_json::from_str(old).unwrap();
        assert_eq!(target.transport, Transport::Mosh);
        assert_eq!(target.model, None);
        assert_eq!(serde_json::to_string(&target).unwrap().len(), old.len());
        target.transport = Transport::Ssh;
        target.model = Some("x".into());
        let text = serde_json::to_string(&target).unwrap();
        assert!(text.contains(r#""model":"x","transport":"ssh""#), "{text}");
        assert_eq!(serde_json::from_str::<Target>(&text).unwrap(), target);
        let setup: Action = serde_json::from_str(r#"{"op":"Setup","provider":"claude"}"#).unwrap();
        assert!(matches!(setup, Action::Setup { model: None, .. }));
        assert!(!setup.read_only());
        let request = |transport| {
            serde_json::to_string(&Request::CreateRemoteAgent(CreateRequest {
                project: "p".into(),
                transport,
                another: false,
            }))
            .unwrap()
        };
        assert_eq!(
            request(Transport::Mosh),
            r#"{"CreateRemoteAgent":{"project":"p"}}"#
        );
        assert!(request(Transport::Ssh).contains(r#""transport":"ssh""#));
    }

    #[test]
    fn remote_text_is_bounded_and_has_no_hidden_characters() {
        let (text, cut) = clean_text(" a\x1b[31m\u{202e}b\r\n\tc\x07 ", 100);
        assert_eq!((text.as_str(), cut), ("a[31mb\n    c", false));
        assert_eq!(clean_text("abc", 2), ("ab".into(), true));
    }

    #[test]
    fn connection_errors_stay_whole_and_name_tsh_login_only_for_teleport() {
        let error = "Command failed (exit status: 255): ERROR: Not logged in.\n";
        for proxy in [
            "proxycommand tsh proxy ssh --proxy=p %r@%h:%p",
            "proxycommand \"/usr/local/bin/tsh\" proxy ssh --proxy=p %r@%h:%p",
        ] {
            let text = connect_error(error, &format!("hostname h\n{proxy}\nport 3022\n"));
            assert!(text.starts_with(error.trim()), "{text}");
            assert!(text.contains("run tsh login"), "{text}");
        }
        for proxy in ["proxyjump bastion", "proxycommand nc tsh.example 22", ""] {
            assert_eq!(connect_error(error, proxy), error.trim());
        }
    }
}
