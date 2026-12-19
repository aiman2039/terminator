//! The relay socket's byte stream: TLS (`wss://`), or plain TCP only for
//! the debug loopback relay (`remote_relay::dev_loopback`, a local
//! `wrangler dev`). Release builds never make a plain stream.
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// A connected byte stream before TLS: an OS TCP socket, an HTTP CONNECT
/// proxy tunnel, or a command dialer's stdin/stdout.
pub(super) trait Conn: Read + Write + Send {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
    /// The socket handshake finished: disarm any connect deadline watchdog.
    fn connected(&self) {}
}

impl Conn for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

/// Type-erased [`Conn`] with the timeout hooks the socket loop needs.
pub(super) struct Io(Box<dyn Conn>);

impl Io {
    pub(super) fn new(conn: impl Conn + 'static) -> Self {
        Self(Box::new(conn))
    }

    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    pub(super) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    pub(super) fn connected(&self) {
        self.0.connected();
    }
}

impl Read for Io {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Io {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub(super) type Tls = rustls::StreamOwned<rustls::ClientConnection, Io>;

pub(super) enum Stream {
    Tls(Box<Tls>),
    Plain(Io),
}

impl Stream {
    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Tls(tls) => tls.sock.set_read_timeout(timeout),
            Self::Plain(io) => io.set_read_timeout(timeout),
        }
    }

    pub(super) fn connected(&self) {
        match self {
            Self::Tls(tls) => tls.sock.connected(),
            Self::Plain(io) => io.connected(),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tls(tls) => tls.read(buf),
            Self::Plain(io) => io.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tls(tls) => tls.write(buf),
            Self::Plain(io) => io.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tls(tls) => tls.flush(),
            Self::Plain(io) => io.flush(),
        }
    }
}

/// `ws://127.0.0.1:PORT/…/v1/rooms/ROOM/ws` for the debug loopback relay,
/// else `None` (the caller makes the `wss://` URL).
pub(super) fn loopback_url(relay_url: &str, room_id: &str) -> Option<String> {
    use terminator_core::remote_relay::{DEV_LOOPBACK_PREFIX, dev_loopback};
    let rest = relay_url.strip_prefix(DEV_LOOPBACK_PREFIX)?;
    if !dev_loopback() {
        return None;
    }
    let secure = format!("wss://127.0.0.1:{rest}");
    let url = terminator_relay_proto::pairing::room_ws_url(&secure, room_id).ok()?;
    Some(url.replacen("wss://", "ws://", 1))
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_loopback_needs_the_debug_switch() {
        let room = terminator_relay_proto::keys::b64(&[7; 16]);
        assert!(!terminator_core::remote_relay::dev_loopback());
        assert_eq!(super::loopback_url("ws://127.0.0.1:8787", &room), None);
        assert_eq!(super::loopback_url("wss://relay.test", &room), None);
    }
}
