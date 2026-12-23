//! One structured request to a program on an SSH host. It uses the shared
//! OpenSSH master. Some proxies do not carry a second session on one
//! connection, so a read that OpenSSH itself could not send goes again on
//! a connection of its own. A request that starts work is never sent twice.
use super::*;
use std::{process::Output, time::Instant};

const SSH_ERROR: i32 = 255;
/// Below the 15-second IPC deadline of `Request::RemoteAgent`.
const FIRST: Duration = Duration::from_secs(10);
const TOTAL: Duration = Duration::from_secs(14);

pub(super) struct Exchange<'a> {
    pub ssh: &'a terminator_core::ssh::SshOptions,
    /// The remote command. The caller quotes every value in it.
    pub command: &'a str,
    pub input: &'a [u8],
    /// The request starts nothing, so a second attempt is safe.
    pub read_only: bool,
}

impl Exchange<'_> {
    fn send(&self, mut ssh: Command, timeout: Duration) -> Result<Output> {
        ssh.arg(self.command);
        let output = run_command(
            ssh,
            CommandOptions {
                input: Some(self.input.to_vec()),
                timeout,
                stdout_limit: 1024 * 1024,
                stderr_limit: STDERR_LIMIT,
                accepted_exit_codes: None,
            },
        )?;
        Ok(output)
    }

    fn unshared(&self, timeout: Duration) -> Result<Output> {
        self.send(unshared_command(self.ssh)?, timeout)
    }
}

pub(super) fn unshared_command(ssh: &terminator_core::ssh::SshOptions) -> Result<Command> {
    let args = terminator_core::ssh::unshared_arguments(ssh)?;
    Ok(command_with_args(ssh, args))
}

/// OpenSSH failed and did not say why. The proxy or the host can refuse a
/// shared connection, and with `ControlPersist` OpenSSH also discards what
/// a ProxyCommand prints (for example an expired `tsh` login). The same
/// call on its own connection works or shows that error.
pub(super) fn shared_connection_failed(output: &Output) -> bool {
    output.status.code() == Some(SSH_ERROR)
        && terminator_core::ssh::SshError::from_stderr(&output.stderr).is_none()
}

impl Shared {
    /// A host whose master failed keeps separate connections until the
    /// daemon restarts, so a later request that starts work uses the
    /// connection that is known to work.
    pub(super) fn exchange(&self, request: &Exchange<'_>) -> Result<Output> {
        let control = self
            .ssh_control(request.ssh)
            .filter(|control| !relock(&self.unshared_hosts).contains(control));
        let Some(control) = control else {
            return request.unshared(FIRST);
        };
        let began = Instant::now();
        let first = request.send(command(request.ssh, Some(&control))?, FIRST)?;
        if !request.read_only || !shared_connection_failed(&first) {
            return Ok(first);
        }
        let second = request.unshared(TOTAL.saturating_sub(began.elapsed()))?;
        if second.status.code() != Some(SSH_ERROR) {
            relock(&self.unshared_hosts).insert(control);
        }
        Ok(second)
    }
}
