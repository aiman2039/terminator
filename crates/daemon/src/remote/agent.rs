//! The PTY carries a fresh challenge over Mosh or its own SSH connection.
//! The structured channel is a separate OpenSSH call with strict host keys.
//! Neither channel on its own can start work.
use super::{channel::Exchange, *};
use base64::{Engine, engine::general_purpose::STANDARD};
use terminator_core::{
    Response, id, quote,
    remote::{
        RemoteSession,
        agent::{Action, CallError, Report, Transport, connection_lost},
    },
};

/// `agent_call.py`: no worker owns the session on the host.
const WORKER_GONE: i32 = 3;

fn python(source: &str, session: &str, transport: Transport) -> Result<String> {
    ensure!(
        session.len() == 36 && session.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
        "Invalid agent session"
    );
    let program = format!(
        "import base64;exec(base64.b64decode('{}'))",
        STANDARD.encode(source)
    );
    Ok(format!(
        "exec python3 -I -u -c {} {} {}",
        quote(&program),
        quote(session),
        match transport {
            Transport::Mosh => "mosh",
            Transport::Ssh => "ssh",
        }
    ))
}

pub(super) fn script(cwd: &str, session: &str, transport: Transport) -> Result<String> {
    let worker = python(include_str!("worker.py"), session, transport)?;
    Ok(format!(
        "set -eu; cd -- {}; umask 077; {worker}",
        quote(cwd)
    ))
}

/// Why the daemon does not send `action`, before anything leaves it.
fn refusal(session: &str, remote: &RemoteSession, action: &Action) -> Option<String> {
    match action {
        Action::Setup {
            model: Some(model), ..
        } => terminator_core::agents::command::check_model(model)
            .err()
            .map(|error| error.to_string()),
        Action::Run { target, prompt, .. } => {
            if target.session != session
                || target.host != remote.ssh.authority()
                || target.transport != remote.transport
            {
                Some("Wrong remote agent".into())
            } else if prompt.trim().is_empty() || prompt.len() > 128 * 1024 {
                Some("Expected a prompt up to 128 KiB".into())
            } else {
                None
            }
        }
        _ => None,
    }
}

impl Shared {
    pub(crate) fn remote_agent(&self, session: &str, action: Action) -> Result<Response> {
        let failed = |error| Ok(Response::RemoteAgentError(error));
        let refused = |reason: String| failed(CallError::Refused(reason));
        let record = relock(&self.state)
            .sessions
            .iter()
            .find(|s| s.id == session)
            .cloned();
        let Some(record) = record else {
            return failed(CallError::Ended);
        };
        // After a lost SSH connection only the known turn can be read.
        let live = record.lifecycle.live();
        if !live && !(connection_lost(&record) && matches!(action, Action::Poll { .. })) {
            return failed(CallError::Ended);
        }
        let Some(remote) = record.remote.filter(|r| r.agent) else {
            return refused("Wrong remote agent".into());
        };
        if let Some(reason) = refusal(session, &remote, &action) {
            return refused(reason);
        }
        let probe = if live { id() } else { String::new() };
        let input = serde_json::to_vec(&(&probe, &action))?;
        if input.len() > 256 * 1024 {
            return refused("Agent request too large".into());
        }
        if live {
            // A delayed probe carries no command and cannot replay a request.
            self.forward_input(
                &self.runtime(session)?,
                format!("\x02{probe}\x05").as_bytes(),
            )?;
        }
        let output = self.exchange(&Exchange {
            ssh: &remote.ssh,
            command: &python(include_str!("agent_call.py"), session, remote.transport)?,
            input: &input,
            read_only: action.read_only() && remote.transport == Transport::Ssh,
        })?;
        if !live && output.status.code() == Some(WORKER_GONE) {
            return failed(CallError::Ended);
        }
        checked(output.status, &output.stderr)?;
        let (echo, report, problem): (String, Option<Report>, String) =
            serde_json::from_slice(&output.stdout)?;
        ensure!(
            echo == probe,
            "{}",
            match remote.transport {
                Transport::Mosh => "No Mosh reply. Check mosh-server and UDP on this host.",
                Transport::Ssh => "The agent terminal did not reply. Check its SSH connection.",
            }
        );
        if !problem.is_empty() {
            return refused(problem);
        }
        let Some(report) = report.filter(|r| r.session == session) else {
            return refused("Wrong remote session".into());
        };
        Ok(Response::RemoteAgent(Box::new(report)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminator_core::remote::agent::{Provider, Target};

    #[test]
    fn the_worker_names_an_unknown_turn_as_the_runner_expects() {
        let error = format!("error=\"{}", terminator_core::remote::agent::UNKNOWN_TURN);
        assert!(include_str!("worker.py").contains(&error));
    }

    #[test]
    fn a_wrong_binding_or_model_is_refused_before_ssh() {
        let remote = RemoteSession {
            agent: true,
            transport: Transport::Ssh,
            ssh: terminator_core::ssh::SshOptions {
                host: "h".into(),
                ..Default::default()
            },
            root: "/".into(),
            cwd: "/".into(),
            editor_socket: None,
        };
        let run = |host: &str, transport| Action::Run {
            target: Target {
                session: "s".into(),
                challenge: "c".into(),
                host: host.into(),
                provider: Provider::Codex,
                model: None,
                transport,
                folder: "/w".into(),
                head: "a".into(),
                thread: "t".into(),
            },
            turn: "turn".into(),
            prompt: "work".into(),
        };
        let setup = |model: &str| Action::Setup {
            provider: Provider::Codex,
            model: Some(model.into()),
        };
        for (action, allowed) in [
            (run("h", Transport::Ssh), true),
            (run("h", Transport::Mosh), false),
            (run("other", Transport::Ssh), false),
            (setup("$(touch x)"), true),
            (setup("--dangerous"), false),
            (setup("a\nb"), false),
        ] {
            assert_eq!(refusal("s", &remote, &action).is_none(), allowed);
        }
    }
}
