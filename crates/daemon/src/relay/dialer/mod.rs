//! Network dialer for the daemon relay WebSocket.
//!
//! The default is the OS TCP dialer. An administrator can select an HTTP
//! CONNECT proxy or a command dialer through managed policy or the
//! `TERMINATOR_RELAY_DIALER*` environment variables. A bad selection fails
//! closed and never falls back to the OS dialer. TLS validation and relay URL
//! validation stay in [`super::socket`] and [`terminator_core::remote_relay`].
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use terminator_core::policy::{DialerMode, EffectivePolicy, Policy};

use super::stream::Io;

mod command;
mod trust;

pub(super) const ENV_MODE: &str = "TERMINATOR_RELAY_DIALER";
pub(super) const ENV_PROXY: &str = "TERMINATOR_RELAY_PROXY";
pub(super) const ENV_COMMAND: &str = "TERMINATOR_RELAY_DIALER_COMMAND";
pub(super) const ENV_TIMEOUT: &str = "TERMINATOR_RELAY_DIALER_TIMEOUT_SECS";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TIMEOUT_SECS: u64 = 120;
const PROXY_RESPONSE_LIMIT: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Dialer {
    Os {
        timeout: Duration,
    },
    Proxy {
        proxy: String,
        timeout: Duration,
    },
    Command {
        program: String,
        timeout: Duration,
        managed: bool,
    },
}

/// Picks the dialer. A managed policy owns the dialer completely: the
/// `TERMINATOR_RELAY_DIALER*` environment variables are ignored, so a local
/// process cannot override a corporate dialer or its timeout.
pub(super) fn select(effective: &EffectivePolicy) -> Result<Dialer> {
    select_with_env(
        effective,
        EnvDialer {
            mode: std::env::var(ENV_MODE).ok(),
            proxy: std::env::var(ENV_PROXY).ok(),
            command: std::env::var(ENV_COMMAND).ok(),
            timeout: std::env::var(ENV_TIMEOUT).ok(),
        },
    )
}

struct EnvDialer {
    mode: Option<String>,
    proxy: Option<String>,
    command: Option<String>,
    timeout: Option<String>,
}

fn select_with_env(effective: &EffectivePolicy, env: EnvDialer) -> Result<Dialer> {
    ensure!(
        effective.error.is_none(),
        "Managed policy is invalid: {}",
        effective.error.as_deref().unwrap_or_default()
    );
    if effective.managed() {
        return from_policy(&effective.policy);
    }
    from_env(env.mode, env.proxy, env.command, env.timeout)
}

fn from_policy(policy: &Policy) -> Result<Dialer> {
    let timeout = policy.dialer.timeout();
    match policy.dialer.mode {
        DialerMode::Os => Ok(Dialer::Os { timeout }),
        DialerMode::Proxy => {
            parse_proxy(&policy.dialer.proxy)?;
            Ok(Dialer::Proxy {
                proxy: policy.dialer.proxy.clone(),
                timeout,
            })
        }
        DialerMode::Command => {
            trust::ManagedCommand::open(&policy.dialer.command)?;
            Ok(Dialer::Command {
                program: policy.dialer.command.clone(),
                timeout,
                managed: true,
            })
        }
    }
}

fn from_env(
    mode: Option<String>,
    proxy: Option<String>,
    command: Option<String>,
    timeout: Option<String>,
) -> Result<Dialer> {
    let mode = mode.unwrap_or_else(|| "os".into());
    let timeout = parse_timeout(timeout.as_deref())?;
    match mode.as_str() {
        "os" => {
            ensure!(
                proxy.is_none() && command.is_none(),
                "Set TERMINATOR_RELAY_DIALER=proxy or command to use a dialer override"
            );
            Ok(Dialer::Os { timeout })
        }
        "proxy" => {
            let proxy = proxy.context("TERMINATOR_RELAY_PROXY is required for proxy mode")?;
            parse_proxy(&proxy)?;
            Ok(Dialer::Proxy { proxy, timeout })
        }
        "command" => {
            let program =
                command.context("TERMINATOR_RELAY_DIALER_COMMAND is required for command mode")?;
            validate_command(&program)?;
            Ok(Dialer::Command {
                program,
                timeout,
                managed: false,
            })
        }
        other => bail!("Unknown TERMINATOR_RELAY_DIALER mode {other:?}; use os, proxy or command"),
    }
}

fn parse_timeout(value: Option<&str>) -> Result<Duration> {
    let Some(value) = value else {
        return Ok(DEFAULT_TIMEOUT);
    };
    let secs: u64 = value
        .parse()
        .map_err(|_| anyhow::anyhow!("Dialer timeout must be a number of seconds"))?;
    ensure!(
        (1..=MAX_TIMEOUT_SECS).contains(&secs),
        "Dialer timeout must be 1–{MAX_TIMEOUT_SECS} seconds"
    );
    Ok(Duration::from_secs(secs))
}

pub(super) fn validate_command(program: &str) -> Result<()> {
    ensure!(
        std::path::Path::new(program).is_absolute()
            && program.len() <= 1024
            && !program.chars().any(|c| c.is_control() || c == '\0'),
        "Dialer command must be an absolute path without control characters"
    );
    Ok(())
}

fn parse_proxy(proxy: &str) -> Result<(String, u16)> {
    let url = url::Url::parse(proxy).context("Dialer proxy must be http://HOST:PORT")?;
    ensure!(
        url.scheme() == "http"
            && url.username().is_empty()
            && url.password().is_none()
            && (url.path() == "/" || url.path().is_empty())
            && url.query().is_none()
            && url.fragment().is_none(),
        "Dialer proxy must be http://HOST:PORT with no credentials, path or query"
    );
    let host = url
        .host_str()
        .context("Dialer proxy has no host")?
        .to_owned();
    let port = url.port().context("Dialer proxy needs an explicit port")?;
    Ok((host, port))
}

impl Dialer {
    pub(super) fn timeout(&self) -> Duration {
        match self {
            Self::Os { timeout } | Self::Proxy { timeout, .. } | Self::Command { timeout, .. } => {
                *timeout
            }
        }
    }

    /// Connects to `host:port` through the selected dialer. No fallback.
    #[cfg(all(test, unix))]
    pub(super) fn connect(&self, host: &str, port: u16) -> Result<Io> {
        self.connect_checked(host, port, true)
    }

    /// Connects like [`Self::connect`], but the OS dialer refuses loopback,
    /// link-local, unspecified and IPv4-mapped addresses unless this is the
    /// exact debug loopback form.
    pub(super) fn connect_checked(
        &self,
        host: &str,
        port: u16,
        allow_loopback: bool,
    ) -> Result<Io> {
        match self {
            Self::Os { timeout } => os_connect(host, port, *timeout, allow_loopback),
            Self::Proxy { proxy, timeout } => proxy_connect(proxy, host, port, *timeout),
            Self::Command {
                program,
                timeout,
                managed,
            } => command::connect(command::Settings {
                program,
                host,
                port,
                timeout: *timeout,
                managed: *managed,
            }),
        }
    }
}

fn deadline(timeout: Duration) -> Instant {
    Instant::now()
        .checked_add(timeout)
        .unwrap_or_else(Instant::now)
}

fn remaining(deadline: Instant) -> Option<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    (!left.is_zero()).then_some(left)
}

fn resolve_before<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    deadline: Instant,
    what: &str,
) -> Result<T> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("relay-resolve".into())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .with_context(|| format!("Cannot start the {what} resolver"))?;
    let left = remaining(deadline).with_context(|| format!("{what} resolution timed out"))?;
    match rx.recv_timeout(left) {
        Ok(value) => Ok(value),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            bail!("{what} resolution timed out")
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            bail!("{what} resolution failed")
        }
    }
}

fn resolve_addresses(
    host: &str,
    port: u16,
    deadline: Instant,
    what: &str,
) -> Result<Vec<std::net::SocketAddr>> {
    let host = host.to_owned();
    let resolved = resolve_before(
        move || {
            (host.as_str(), port)
                .to_socket_addrs()
                .map(|addresses| addresses.collect::<Vec<_>>())
        },
        deadline,
        what,
    )?;
    let addresses = resolved.with_context(|| format!("Cannot resolve the {what}"))?;
    ensure!(!addresses.is_empty(), "Cannot resolve the {what}");
    Ok(addresses)
}

fn os_connect(host: &str, port: u16, timeout: Duration, allow_loopback: bool) -> Result<Io> {
    let deadline = deadline(timeout);
    let addresses = resolve_addresses(host, port, deadline, "relay host")?;
    let addresses: Vec<_> = addresses
        .into_iter()
        .filter(|address| {
            if allow_loopback {
                address.ip().is_loopback()
            } else {
                !terminator_core::remote_relay::blocked_resolved_ip(address.ip())
            }
        })
        .collect();
    ensure!(
        !addresses.is_empty(),
        "Relay host resolves only to a blocked address"
    );
    let mut last = None;
    for address in addresses {
        let Some(left) = remaining(deadline) else {
            break;
        };
        match TcpStream::connect_timeout(&address, left) {
            Ok(tcp) => {
                tcp.set_nodelay(true)?;
                return Ok(Io::new(tcp));
            }
            Err(error) => last = Some(error),
        }
    }
    match last {
        Some(error) => Err(anyhow::Error::from(error)).context("Cannot reach the relay"),
        None => bail!("Cannot reach the relay"),
    }
}

fn read_proxy_answer(tcp: &mut TcpStream, deadline: Instant) -> Result<Vec<u8>> {
    let mut response = Vec::new();
    let mut chunk = [0u8; 512];
    let mut complete = false;
    loop {
        let left = remaining(deadline).context("Proxy CONNECT timed out")?;
        tcp.set_read_timeout(Some(left))?;
        let read = match tcp.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                bail!("Proxy CONNECT timed out");
            }
            Err(error) => return Err(error).context("Cannot read the proxy CONNECT answer"),
        };
        ensure!(
            response.len().saturating_add(read) <= PROXY_RESPONSE_LIMIT,
            "Proxy CONNECT answer is too large"
        );
        let Some(part) = chunk.get(..read) else {
            break;
        };
        response.extend_from_slice(part);
        if response.windows(4).any(|window| window == b"\r\n\r\n") {
            complete = true;
            break;
        }
    }
    ensure!(
        complete,
        "Proxy closed the connection before the CONNECT answer was complete"
    );
    Ok(response)
}

/// Opens an HTTP CONNECT tunnel to `host:port`, then leaves TLS to the caller.
fn proxy_connect(proxy: &str, host: &str, port: u16, timeout: Duration) -> Result<Io> {
    let (proxy_host, proxy_port) = parse_proxy(proxy)?;
    ensure!(
        !host.chars().any(|c| c.is_control() || c.is_whitespace()),
        "Relay host is not valid"
    );
    let deadline = deadline(timeout);
    let addresses = resolve_addresses(&proxy_host, proxy_port, deadline, "proxy host")?;
    let mut last = None;
    let mut tcp = None;
    for address in addresses {
        let Some(left) = remaining(deadline) else {
            break;
        };
        match TcpStream::connect_timeout(&address, left) {
            Ok(stream) => {
                tcp = Some(stream);
                break;
            }
            Err(error) => last = Some(error),
        }
    }
    let mut tcp = match tcp {
        Some(tcp) => tcp,
        None => match last {
            Some(error) => {
                return Err(anyhow::Error::from(error)).context("Cannot reach the relay proxy");
            }
            None => bail!("Proxy connect timed out"),
        },
    };
    tcp.set_nodelay(true)?;
    tcp.set_write_timeout(Some(timeout))?;
    let authority = format!("{host}:{port}");
    let request = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: keep-alive\r\n\r\n"
    );
    let write_left = remaining(deadline).context("Proxy CONNECT timed out")?;
    tcp.set_write_timeout(Some(write_left))?;
    tcp.write_all(request.as_bytes())
        .context("Cannot write the proxy CONNECT request")?;
    tcp.flush()?;
    let response = read_proxy_answer(&mut tcp, deadline)?;
    let text = String::from_utf8_lossy(&response);
    let status_line = text.split("\r\n").next().unwrap_or_default();
    let valid_prefix = status_line.starts_with("HTTP/1.0 ") || status_line.starts_with("HTTP/1.1 ");
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok());
    ensure!(
        valid_prefix && status.is_some_and(|code| (200..300).contains(&code)),
        "Proxy refused the CONNECT tunnel"
    );
    let header_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index.saturating_add(4))
        .unwrap_or(response.len());
    ensure!(
        response.len() == header_end,
        "Proxy sent data before the tunnel was ready"
    );
    Ok(Io::new(tcp))
}

/// Runs an administrator-supplied dialer helper. It receives `HOST PORT` in
/// argv (no secrets) and bridges stdin/stdout to the relay.
#[cfg(test)]
mod tests;
