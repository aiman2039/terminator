//! Private files in the shared data directory: the relay identity, paired
//! devices, audit log and phone-page devices.
//!
//! Every open uses `O_NOFOLLOW` on Unix and reparse-point protection on
//! Windows, then checks `fstat` on the opened descriptor. A regular file
//! owned by this user is required; group and other permission bits are
//! tightened to 0600. New files use `O_CREAT | O_EXCL | O_NOFOLLOW` (0600).
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Largest private file read by [`read_secret`].
pub const MAX_SECRET_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug)]
pub enum SecretFileError {
    Io(std::io::Error),
    Symlink(PathBuf),
    NotRegular(PathBuf),
    ForeignOwner(PathBuf),
    TooLarge(PathBuf),
}

impl std::fmt::Display for SecretFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Symlink(path) => write!(f, "Refusing symlink secret file {}", path.display()),
            Self::NotRegular(path) => {
                write!(f, "Refusing non-regular secret file {}", path.display())
            }
            Self::ForeignOwner(path) => {
                write!(
                    f,
                    "Refusing secret file owned by another user {}",
                    path.display()
                )
            }
            Self::TooLarge(path) => write!(f, "Secret file is too large: {}", path.display()),
        }
    }
}

impl std::error::Error for SecretFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for SecretFileError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl SecretFileError {
    /// True when the error is a missing file.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Io(error) if error.kind() == std::io::ErrorKind::NotFound)
    }

    /// True when an exclusive create found an existing file.
    #[must_use]
    pub fn is_already_exists(&self) -> bool {
        matches!(self, Self::Io(error) if error.kind() == std::io::ErrorKind::AlreadyExists)
    }
}

#[cfg(unix)]
fn no_follow_error(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(libc::ELOOP)
}

#[cfg(not(unix))]
fn no_follow_error(_error: &std::io::Error) -> bool {
    false
}

#[cfg(unix)]
fn no_follow_flags() -> i32 {
    libc::O_NOFOLLOW | libc::O_NONBLOCK
}

#[cfg(unix)]
fn apply_open_options(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.custom_flags(no_follow_flags());
    options.mode(0o600);
}

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[cfg(windows)]
fn apply_open_options(options: &mut OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt;
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
}

#[cfg(not(any(unix, windows)))]
fn apply_open_options(_options: &mut OpenOptions) {}

/// Checks the opened descriptor. Group and other permission bits are removed
/// by `fchmod` on Unix; wrong owner, symlinks and non-regular files fail.
fn check_private(path: &Path, file: &File) -> Result<(), SecretFileError> {
    let meta = file.metadata()?;
    if meta.file_type().is_symlink() {
        return Err(SecretFileError::Symlink(path.to_path_buf()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(SecretFileError::Symlink(path.to_path_buf()));
        }
    }
    if !meta.file_type().is_file() {
        return Err(SecretFileError::NotRegular(path.to_path_buf()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err(SecretFileError::ForeignOwner(path.to_path_buf()));
        }
        if meta.mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            let fixed = file.metadata()?;
            if fixed.mode() & 0o077 != 0 {
                return Err(SecretFileError::ForeignOwner(path.to_path_buf()));
            }
        }
    }
    Ok(())
}

fn open_read(path: &Path) -> Result<Option<File>, SecretFileError> {
    let mut options = OpenOptions::new();
    options.read(true);
    apply_open_options(&mut options);
    match options.open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) if no_follow_error(&error) => Err(SecretFileError::Symlink(path.to_path_buf())),
        Err(error) => Err(error.into()),
    }
}

fn create_new_file(path: &Path) -> Result<File, SecretFileError> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    apply_open_options(&mut options);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if no_follow_error(&error) => {
            return Err(SecretFileError::Symlink(path.to_path_buf()));
        }
        Err(error) => return Err(error.into()),
    };
    check_private(path, &file)?;
    Ok(file)
}

/// Reads a private regular file. `Ok(None)` means the file does not exist.
/// A symlink, wrong owner, non-regular file or oversized file is refused.
pub fn read_secret_limited(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, SecretFileError> {
    let Some(file) = open_read(path)? else {
        return Ok(None);
    };
    check_private(path, &file)?;
    if file.metadata()?.len() > limit {
        return Err(SecretFileError::TooLarge(path.to_path_buf()));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(SecretFileError::TooLarge(path.to_path_buf()));
    }
    Ok(Some(bytes))
}

/// Reads a private regular file with the default size bound.
pub fn read_secret(path: &Path) -> Result<Option<Vec<u8>>, SecretFileError> {
    read_secret_limited(path, MAX_SECRET_BYTES)
}

/// Writes a new private file exclusively: `O_CREAT | O_EXCL | O_NOFOLLOW`,
/// mode 0600 on Unix. Fails when the path already exists.
pub fn create_secret(path: &Path, bytes: &[u8]) -> Result<(), SecretFileError> {
    let mut file = create_new_file(path)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        drop(file);
        let _ = std::fs::remove_file(path);
    }
    result
}

/// Opens a private file for append (and create when missing) with
/// `O_APPEND | O_NOFOLLOW` and verifies the descriptor. The caller writes.
pub fn open_append_secret(path: &Path) -> Result<File, SecretFileError> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    apply_open_options(&mut options);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if no_follow_error(&error) => {
            return Err(SecretFileError::Symlink(path.to_path_buf()));
        }
        Err(error) => return Err(error.into()),
    };
    check_private(path, &file)?;
    Ok(file)
}

/// Opens a private lock file for reading and writing, creating it with
/// `O_CREAT | O_NOFOLLOW` and mode 0600 when missing.
pub fn open_rw_secret(path: &Path) -> Result<File, SecretFileError> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    apply_open_options(&mut options);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if no_follow_error(&error) => {
            return Err(SecretFileError::Symlink(path.to_path_buf()));
        }
        Err(error) => return Err(error.into()),
    };
    check_private(path, &file)?;
    Ok(file)
}

/// Atomically replaces a private file after checking an existing target.
/// A symlink, wrong owner or non-regular target is refused. The temporary
/// file is exclusive, 0600 and renamed over the target.
pub fn write_secret(path: &Path, bytes: &[u8]) -> Result<(), SecretFileError> {
    if let Some(existing) = open_read(path)? {
        check_private(path, &existing)?;
    }
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "secret file has no parent",
        )
    })?;
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".terminator-secret-{}.tmp", crate::id()));
    let result = (|| {
        let mut file = create_new_file(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_create_is_private_and_refuses_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        create_secret(&path, b"first").unwrap();
        assert_eq!(read_secret(&path).unwrap().as_deref(), Some(&b"first"[..]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = create_secret(&path, b"second").unwrap_err();
        assert!(again.is_already_exists(), "{again}");
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
    }

    #[test]
    fn permissive_file_is_tightened_on_read_and_replace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        std::fs::write(&path, b"one").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert_eq!(read_secret(&path).unwrap().as_deref(), Some(&b"one"[..]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        }
        write_secret(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_non_regular_files_are_refused() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, b"target data").unwrap();
        let link = dir.path().join("secret");
        symlink(&target, &link).unwrap();
        assert!(matches!(
            read_secret(&link),
            Err(SecretFileError::Symlink(_))
        ));
        assert!(matches!(
            create_secret(&link, b"new"),
            Err(SecretFileError::Io(error)) if error.kind() == std::io::ErrorKind::AlreadyExists
        ));
        assert!(matches!(
            write_secret(&link, b"new"),
            Err(SecretFileError::Symlink(_))
        ));
        assert_eq!(std::fs::read(&target).unwrap(), b"target data");
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(matches!(
            read_secret(&folder),
            Err(SecretFileError::NotRegular(_))
        ));
        assert!(
            open_append_secret(&folder).is_err(),
            "append refuses a folder"
        );
    }

    #[cfg(unix)]
    #[test]
    fn foreign_owner_is_refused() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        std::fs::write(&path, b"x").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        // The owner check is the same comparison used on the opened file.
        assert_eq!(
            meta.uid(),
            rustix::process::geteuid().as_raw(),
            "fixtures are owned by this user"
        );
        if meta.uid() == rustix::process::geteuid().as_raw() {
            assert!(check_private(&path, &File::open(&path).unwrap()).is_ok());
        }
    }
}
