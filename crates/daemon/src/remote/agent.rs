//! The PTY carries a fresh challenge. The structured channel uses the
//! existing OpenSSH master. Neither channel on its own can start work.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use terminator_core::{
    Response, id, quote,
    remote::agent::{Action, CallError, Report},
};

fn python(source: &str, session: &str) -> Result<String> {
    ensure!(
        session.len() == 36 && session.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
        "Invalid agent session"
    );
    let program = format!(
        "import base64;exec(base64.b64decode('{}'))",
        STANDARD.encode(source)
    );
    Ok(format!(
        "exec python3 -I -u -c {} {}",
        quote(&program),
        quote(session)
    ))
}

pub(super) fn script(cwd: &str, session: &str) -> Result<String> {
    let worker = python(include_str!("worker.py"), session)?;
    Ok(format!(
        "set -eu; cd -- {}; umask 077; {worker}",
        quote(cwd)
    ))
}

impl Shared {
    pub(crate) fn remote_agent(&self, session: &str, action: Action) -> Result<Response> {
        let refused = |reason: &str| {
            Ok(Response::RemoteAgentError(CallError::Refused(
                reason.into(),
            )))
        };
        let remote = {
            let state = relock(&self.state);
            let Some(live) = state
                .sessions
                .iter()
                .find(|s| s.id == session && s.lifecycle.live())
            else {
                return Ok(Response::RemoteAgentError(CallError::Ended));
            };
            let Some(remote) = live.remote.as_ref().filter(|r| r.agent) else {
                return refused("Wrong remote agent");
            };
            remote.clone()
        };
        if let Action::Run { target, prompt, .. } = &action {
            if target.session != session || target.host != remote.ssh.authority() {
                return refused("Wrong remote agent");
            }
            if prompt.trim().is_empty() || prompt.len() > 128 * 1024 {
                return refused("Expected a prompt up to 128 KiB");
            }
        }
        let mut ssh = command(&remote.ssh, self.ssh_control(&remote.ssh).as_deref())?;
        ssh.arg(python(include_str!("agent_call.py"), session)?);
        let probe = id();
        let input = serde_json::to_vec(&(&probe, &action))?;
        if input.len() > 256 * 1024 {
            return refused("Agent request too large");
        }
        // A delayed probe carries no command and cannot replay a request.
        self.forward_input(
            &self.runtime(session)?,
            format!("\x02{probe}\x05").as_bytes(),
        )?;
        let output = run_command(
            ssh,
            CommandOptions {
                input: Some(input),
                timeout: Duration::from_secs(10),
                stdout_limit: 1024 * 1024,
                stderr_limit: STDERR_LIMIT,
                accepted_exit_codes: None,
            },
        )?;
        checked(output.status, &output.stderr)?;
        let (echo, report, problem): (String, Option<Report>, String) =
            serde_json::from_slice(&output.stdout)?;
        ensure!(
            echo == probe,
            "No Mosh reply. Check mosh-server and UDP on this host."
        );
        if !problem.is_empty() {
            return refused(&problem);
        }
        let Some(report) = report.filter(|r| r.session == session) else {
            return refused("Wrong remote session");
        };
        Ok(Response::RemoteAgent(Box::new(report)))
    }
}
