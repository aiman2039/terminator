//! Write readiness of a descriptor the caller keeps open.
use std::os::fd::RawFd;

/// True when a small write to `fd` does not block now. Never waits.
#[must_use]
pub fn write_ready(fd: RawFd) -> bool {
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: `poll` is one valid `pollfd` for the call; a zero timeout
    // returns at once, and a stale descriptor only reports `POLLNVAL`.
    let ready = unsafe { libc::poll(&raw mut poll, 1, 0) };
    ready > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_full_buffer_is_not_ready_until_the_peer_reads() {
        let (mut writer, mut peer) = UnixStream::pair().unwrap();
        writer.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        assert!(write_ready(writer.as_raw_fd()));
        while writer.write(&[0; 1024]).is_ok() {}
        assert!(!write_ready(writer.as_raw_fd()));
        while peer.read(&mut [0; 1024]).is_ok() {}
        assert!(write_ready(writer.as_raw_fd()));
    }
}
