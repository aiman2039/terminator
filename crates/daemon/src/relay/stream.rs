//! The relay socket's byte stream: TLS (`wss://`), or plain TCP only for
//! the debug loopback relay (`remote_relay::dev_loopback`, a local
//! `wrangler dev`). Release builds never make a plain stream.
use std::io::{Read, Result, Write};
use std::net::TcpStream;

pub(super) type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

pub(super) enum Stream {
    Tls(Box<Tls>),
    Plain(TcpStream),
}

impl Stream {
    pub(super) fn tcp(&self) -> &TcpStream {
        match self {
            Self::Tls(tls) => &tls.sock,
            Self::Plain(tcp) => tcp,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self {
            Self::Tls(tls) => tls.read(buf),
            Self::Plain(tcp) => tcp.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        match self {
            Self::Tls(tls) => tls.write(buf),
            Self::Plain(tcp) => tcp.write(buf),
        }
    }

    fn flush(&mut self) -> Result<()> {
        match self {
            Self::Tls(tls) => tls.flush(),
            Self::Plain(tcp) => tcp.flush(),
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
