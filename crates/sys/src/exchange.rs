//! Atomic directory exchange and writability checks for Linux archive updates.
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const RENAME_EXCHANGE: libc::c_uint = 2;

fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

/// Exchanges two existing paths atomically with `renameat2(RENAME_EXCHANGE)`.
/// Unsupported kernels return `ENOSYS`/`EINVAL` so the caller can fall back.
pub fn rename_exchange(old: &Path, new: &Path) -> io::Result<()> {
    let old = c_path(old)?;
    let new = c_path(new)?;
    // SAFETY: Both paths are valid NUL-terminated C strings for the duration
    // of the call; renameat2 does not retain them.
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            old.as_ptr(),
            libc::AT_FDCWD,
            new.as_ptr(),
            RENAME_EXCHANGE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// True when this user may create and remove entries in `path`.
pub fn can_write_dir(path: &Path) -> bool {
    let Ok(path) = c_path(path) else {
        return false;
    };
    // SAFETY: `path` is a valid NUL-terminated C string; `access` reads it only.
    unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_swaps_two_directories_and_keeps_their_contents() {
        let parent =
            std::env::temp_dir().join(format!("terminator-sys-exchange-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        let first = parent.join("first");
        let second = parent.join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(first.join("which"), "first").unwrap();
        std::fs::write(second.join("which"), "second").unwrap();
        rename_exchange(&first, &second).unwrap();
        assert_eq!(std::fs::read(first.join("which")).unwrap(), b"second");
        assert_eq!(std::fs::read(second.join("which")).unwrap(), b"first");
        assert!(can_write_dir(&parent));
        let _ = std::fs::remove_dir_all(&parent);
    }
}
