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

pub(super) const ENV_MODE: &str = "TERMINATOR_RELAY_DIALER";
pub(super) const ENV_PROXY: &str = "TERMINATOR_RELAY_PROXY";
pub(super) const ENV_COMMAND: &str = "TERMINATOR_RELAY_DIALER_COMMAND";
pub(super) const ENV_TIMEOUT: &str = "TERMINATOR_RELAY_DIALER_TIMEOUT_SECS";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TIMEOUT_SECS: u64 = 120;
const PROXY_RESPONSE_LIMIT: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Dialer {
    Os { timeout: Duration },
    Proxy { proxy: String, timeout: Duration },
    Command { program: String, timeout: Duration },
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
            validate_command(&policy.dialer.command)?;
            Ok(Dialer::Command {
                program: policy.dialer.command.clone(),
                timeout,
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
            Ok(Dialer::Command { program, timeout })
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
    pub(super) fn connect(&self, host: &str, port: u16) -> Result<Io> {
        match self {
            Self::Os { timeout } => os_connect(host, port, *timeout),
            Self::Proxy { proxy, timeout } => proxy_connect(proxy, host, port, *timeout),
            Self::Command { program, timeout } => command::connect(program, host, port, *timeout),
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

fn os_connect(host: &str, port: u16, timeout: Duration) -> Result<Io> {
    let addresses: Vec<_> = (host, port)
        .to_socket_addrs()
        .context("Cannot resolve the relay host")?
        .collect();
    ensure!(!addresses.is_empty(), "Cannot resolve the relay host");
    let deadline = deadline(timeout);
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

/// Opens an HTTP CONNECT tunnel to `host:port`, then leaves TLS to the caller.
fn proxy_connect(proxy: &str, host: &str, port: u16, timeout: Duration) -> Result<Io> {
    let (proxy_host, proxy_port) = parse_proxy(proxy)?;
    ensure!(
        !host.chars().any(|c| c.is_control() || c.is_whitespace()),
        "Relay host is not valid"
    );
    let deadline = deadline(timeout);
    let address = (proxy_host.as_str(), proxy_port)
        .to_socket_addrs()
        .context("Cannot resolve the proxy host")?
        .next()
        .context("Cannot resolve the proxy host")?;
    let left = remaining(deadline).context("Proxy connect timed out")?;
    let mut tcp =
        TcpStream::connect_timeout(&address, left).context("Cannot reach the relay proxy")?;
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    let authority = format!("{host}:{port}");
    let request = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: keep-alive\r\n\r\n"
    );
    tcp.write_all(request.as_bytes())
        .context("Cannot write the proxy CONNECT request")?;
    tcp.flush()?;
    let mut response = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        let read = tcp
            .read(&mut chunk)
            .context("Cannot read the proxy CONNECT answer")?;
        if read == 0 {
            break;
        }
        ensure!(
            response.len().saturating_add(read) <= PROXY_RESPONSE_LIMIT,
            "Proxy CONNECT answer is too large"
        );
        let Some(part) = chunk.get(..read) else {
            break;
        };
        response.extend_from_slice(part);
        if response.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&response);
    let status = text
        .split("\r\n")
        .next()
        .unwrap_or_default()
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok());
    ensure!(
        status.is_some_and(|code| (200..300).contains(&code)),
        "Proxy refused the CONNECT tunnel"
    );
    if response.windows(4).any(|w| w == b"\r\n\r\n") {
        // The proxy sent only the headers; any extra bytes are rare and rejected.
        let header_end = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| i.saturating_add(4))
            .unwrap_or(response.len());
        ensure!(
            response.len() == header_end,
            "Proxy sent data before the tunnel was ready"
        );
    }
    Ok(Io::new(tcp))
}

/// Runs an administrator-supplied dialer helper. It receives `HOST PORT` in
/// argv (no secrets) and bridges stdin/stdout to the relay.
#[cfg(test)]
mod tests {
    use super::*;

    fn env(
        mode: Option<&str>,
        proxy: Option<&str>,
        command: Option<&str>,
        t: Option<&str>,
    ) -> Result<Dialer> {
        from_env(
            mode.map(str::to_owned),
            proxy.map(str::to_owned),
            command.map(str::to_owned),
            t.map(str::to_owned),
        )
    }

    #[test]
    fn default_selection_is_the_os_dialer() {
        assert_eq!(
            env(None, None, None, None).unwrap(),
            Dialer::Os {
                timeout: Duration::from_secs(10)
            }
        );
        assert!(
            matches!(env(Some("os"), None, None, Some("30")).unwrap(), Dialer::Os { timeout } if timeout == Duration::from_secs(30))
        );
    }

    #[test]
    fn proxy_and_command_selection_reads_admin_values() {
        let proxy = env(
            Some("proxy"),
            Some("http://proxy.corp.test:3128"),
            None,
            Some("20"),
        );
        assert!(
            matches!(proxy.unwrap(), Dialer::Proxy { timeout, .. } if timeout == Duration::from_secs(20))
        );
        let command = env(Some("command"), None, Some("/opt/corp/dialer"), None).unwrap();
        assert_eq!(
            command,
            Dialer::Command {
                program: "/opt/corp/dialer".into(),
                timeout: Duration::from_secs(10)
            }
        );
    }

    #[test]
    fn bad_dialer_selection_fails_closed() {
        for bad in [
            env(Some("vpn"), None, None, None),
            env(Some("proxy"), None, None, None),
            env(
                Some("proxy"),
                Some("http://user:pw@proxy.test:3128"),
                None,
                None,
            ),
            env(Some("proxy"), Some("socks5://proxy.test:1080"), None, None),
            env(Some("proxy"), Some("http://proxy.test"), None, None),
            env(Some("command"), None, None, None),
            env(Some("command"), None, Some("relative/dialer"), None),
            env(Some("command"), None, Some("/opt/dialer\n"), None),
            env(Some("os"), Some("http://proxy.test:3128"), None, None),
            env(None, Some("http://proxy.test:3128"), None, None),
            env(Some("os"), None, None, Some("0")),
            env(Some("os"), None, None, Some("121")),
            env(Some("os"), None, None, Some("x")),
        ] {
            assert!(bad.is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn command_dialer_gets_only_host_and_port_in_argv() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("dialer.sh");
        std::fs::write(&script, "#!/bin/sh\nprintf '%s %s\\n' \"$1\" \"$2\"\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let dialer = Dialer::Command {
            program: script.display().to_string(),
            timeout: Duration::from_secs(2),
        };
        let io = dialer.connect("relay.corp.test", 443).unwrap();
        assert_eq!(dialer.timeout(), Duration::from_secs(2));
        io.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        io.connected();
        let mut reader = io;
        let mut buf = [0u8; 64];
        let mut text = Vec::new();
        for _ in 0..4 {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Some(part) = buf.get(..n) {
                        text.extend_from_slice(part);
                    }
                    if text.contains(&b'\n') {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        assert_eq!(String::from_utf8_lossy(&text).trim(), "relay.corp.test 443");
    }

    #[test]
    fn managed_policy_dialer_wins_and_invalid_policy_refuses() {
        let policy = Policy::parse(
            "version = 1\n[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.corp.test:3128\"\n",
        )
        .unwrap();
        let effective = EffectivePolicy {
            policy,
            source: Some(std::path::PathBuf::from("/etc/terminator/policy.toml")),
            error: None,
        };
        assert!(matches!(select(&effective).unwrap(), Dialer::Proxy { .. }));
        let invalid = EffectivePolicy {
            policy: Policy::restrictive(),
            source: None,
            error: Some("bad policy".into()),
        };
        assert!(select(&invalid).is_err());
    }

    #[test]
    fn managed_policy_dialer_ignores_environment_overrides_and_keeps_timeout() {
        let os_policy = EffectivePolicy {
            policy: Policy::parse("version = 1\n[dialer]\ntimeout_seconds = 30\n").unwrap(),
            source: Some("/etc/terminator/policy.toml".into()),
            error: None,
        };
        let selected = select_with_env(
            &os_policy,
            EnvDialer {
                mode: Some("proxy".into()),
                proxy: Some("http://evil.proxy:3128".into()),
                command: None,
                timeout: Some("3".into()),
            },
        )
        .unwrap();
        assert_eq!(
            selected,
            Dialer::Os {
                timeout: Duration::from_secs(30)
            }
        );
        let proxy_policy = EffectivePolicy {
            policy: Policy::parse(
                "version = 1\n[dialer]\nmode = \"proxy\"\nproxy = \"http://proxy.corp.test:3128\"\ntimeout_seconds = 45\n",
            )
            .unwrap(),
            source: Some("/etc/terminator/policy.toml".into()),
            error: None,
        };
        let selected = select_with_env(
            &proxy_policy,
            EnvDialer {
                mode: Some("command".into()),
                proxy: Some("http://evil.proxy:3128".into()),
                command: Some("/bin/evil".into()),
                timeout: Some("1".into()),
            },
        )
        .unwrap();
        assert_eq!(
            selected,
            Dialer::Proxy {
                proxy: "http://proxy.corp.test:3128".into(),
                timeout: Duration::from_secs(45)
            }
        );
    }

    #[test]
    fn unmanaged_install_still_uses_environment_overrides() {
        let unmanaged = EffectivePolicy::default();
        let selected = select_with_env(
            &unmanaged,
            EnvDialer {
                mode: Some("proxy".into()),
                proxy: Some("http://proxy.local:3128".into()),
                command: None,
                timeout: Some("7".into()),
            },
        )
        .unwrap();
        assert_eq!(
            selected,
            Dialer::Proxy {
                proxy: "http://proxy.local:3128".into(),
                timeout: Duration::from_secs(7)
            }
        );
    }
}
