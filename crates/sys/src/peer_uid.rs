//! Unix domain socket peer credentials: the effective user id of the
//! connected peer, used by local IPC servers to reject other OS users.

use std::io;
use std::os::fd::AsFd;

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "openbsd",
    target_os = "netbsd"
))]
pub fn unix_peer_uid<F: AsFd>(socket: F) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let fd = socket.as_fd().as_raw_fd();
    let mut uid: libc::uid_t = 0;
    let mut gid: libc::gid_t = 0;
    // SAFETY: `fd` is a valid open Unix socket descriptor borrowed for this
    // call, and `uid`/`gid` are valid out-pointers.
    let result = unsafe { libc::getpeereid(fd, &raw mut uid, &raw mut gid) };
    if result == 0 {
        Ok(uid)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn unix_peer_uid<F: AsFd>(socket: F) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let fd = socket.as_fd().as_raw_fd();
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let size = std::mem::size_of::<libc::ucred>();
    let mut len = libc::socklen_t::try_from(size)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "ucred size"))?;
    // SAFETY: `fd` is a valid open Unix socket descriptor borrowed for this
    // call; `cred` and `len` are valid in/out buffers for SO_PEERCRED.
    let result = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if usize::try_from(len).ok() != Some(size) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected peer credential size",
        ));
    }
    Ok(cred.uid)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "linux",
    target_os = "android"
)))]
pub fn unix_peer_uid<F: AsFd>(_socket: F) -> io::Result<u32> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "peer credentials are not supported on this platform",
    ))
}
