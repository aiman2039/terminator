//! Trust checks for a managed-policy dialer command.
//!
//! Unix opens the command with `O_NOFOLLOW | O_NONBLOCK`, checks `fstat`
//! metadata on that descriptor and checks the parent folder. On Linux the
//! checked descriptor is executed through `/proc/self/fd`; elsewhere the
//! descriptor stays open through spawn and the trusted parent folder prevents
//! unprivileged replacement. Windows opens with reparse points disabled and
//! only read sharing (blocking write/delete while the handle is held) and
//! checks the owner, DACL and parent folder ACL.
use anyhow::{Context, Result, ensure};
use std::fs::File;
use std::path::Path;
use std::process::Command;

use super::validate_command;

pub(super) struct ManagedCommand {
    file: File,
    #[cfg(target_os = "linux")]
    proc_path: Option<String>,
}

impl ManagedCommand {
    pub(super) fn open(program: &str) -> Result<Self> {
        validate_command(program)?;
        let file = open_file(program)?;
        check_file(program, &file)?;
        check_parent(program)?;
        #[cfg(target_os = "linux")]
        let proc_path = proc_path(&file);
        Ok(Self {
            file,
            #[cfg(target_os = "linux")]
            proc_path,
        })
    }

    /// Builds the command that executes the checked descriptor when possible.
    pub(super) fn command(&self, program: &str) -> Result<Command> {
        #[cfg(target_os = "linux")]
        if let Some(path) = &self.proc_path {
            use std::os::unix::io::AsRawFd;
            use std::os::unix::process::CommandExt;
            let mut command = Command::new(path);
            command.arg0(program);
            terminator_sys::clear_cloexec_in_child(&mut command, self.file.as_raw_fd());
            return Ok(command);
        }
        #[cfg(unix)]
        let mut command = Command::new(program);
        #[cfg(not(unix))]
        let command = Command::new(program);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.arg0(program);
        }
        Ok(command)
    }

    /// Keeps the verified handle alive across the spawn call.
    pub(super) fn guard(&self) -> &File {
        &self.file
    }
}

#[cfg(target_os = "linux")]
fn proc_path(file: &File) -> Option<String> {
    use std::os::unix::io::AsRawFd;
    let path = format!("/proc/self/fd/{}", file.as_raw_fd());
    std::fs::metadata(&path).ok().map(|_| path)
}

#[cfg(unix)]
fn open_file(program: &str) -> Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let flags = i32::try_from(flags.bits()).context("Dialer open flags out of range")?;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(program)
        .with_context(|| format!("Managed dialer command {program} cannot be opened"))
}

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;

#[cfg(windows)]
fn open_file(program: &str) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(program)
        .with_context(|| format!("Managed dialer command {program} cannot be opened"))
}

#[cfg(not(any(unix, windows)))]
fn open_file(program: &str) -> Result<File> {
    File::open(program)
        .with_context(|| format!("Managed dialer command {program} cannot be opened"))
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
pub(super) struct CommandAttrs {
    pub(super) uid: u32,
    pub(super) mode: u32,
}

#[cfg(unix)]
pub(super) fn check_command_attrs(attrs: CommandAttrs) -> Result<()> {
    ensure!(
        attrs.uid == 0,
        "Managed dialer command must be owned by root"
    );
    ensure!(
        attrs.mode & 0o022 == 0,
        "Managed dialer command must not be group or other writable"
    );
    Ok(())
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
pub(super) struct CommandDirAttrs {
    pub(super) uid: u32,
    pub(super) mode: u32,
}

#[cfg(unix)]
pub(super) fn check_command_dir_attrs(attrs: CommandDirAttrs) -> Result<()> {
    ensure!(
        attrs.uid == 0,
        "Managed dialer command folder must be owned by root"
    );
    ensure!(
        attrs.mode & 0o022 == 0,
        "Managed dialer command folder must not be group or other writable"
    );
    Ok(())
}

#[cfg(unix)]
fn check_file(program: &str, file: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let meta = file
        .metadata()
        .with_context(|| format!("Managed dialer command {program} cannot be read"))?;
    ensure!(
        meta.file_type().is_file(),
        "Managed dialer command must be a regular file"
    );
    check_command_attrs(CommandAttrs {
        uid: meta.uid(),
        mode: meta.mode(),
    })
}

#[cfg(windows)]
fn check_file(program: &str, file: &File) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    use std::os::windows::io::AsRawHandle;
    let meta = file
        .metadata()
        .with_context(|| format!("Managed dialer command {program} cannot be read"))?;
    ensure!(
        meta.file_type().is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Managed dialer command must be a regular file"
    );
    match terminator_sys::policy_file_trust(file.as_raw_handle()) {
        Ok(()) => Ok(()),
        Err(terminator_sys::PolicyTrustError::Owner) => {
            anyhow::bail!("Managed dialer command must be owned by an administrator")
        }
        Err(terminator_sys::PolicyTrustError::Writable) => {
            anyhow::bail!("Managed dialer command must not be writable by other users")
        }
        Err(terminator_sys::PolicyTrustError::Unreadable) => {
            anyhow::bail!("Managed dialer command security cannot be read")
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn check_file(program: &str, file: &File) -> Result<()> {
    ensure!(
        file.metadata()?.file_type().is_file(),
        "Managed dialer command must be a regular file"
    );
    let _ = program;
    Ok(())
}

#[cfg(unix)]
fn check_parent(program: &str) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let parent = Path::new(program)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .context("Managed dialer command must have a parent folder")?;
    let meta = std::fs::symlink_metadata(parent)
        .with_context(|| format!("Managed dialer command folder {parent:?} cannot be read"))?;
    ensure!(
        meta.file_type().is_dir(),
        "Managed dialer command folder must be a directory"
    );
    check_command_dir_attrs(CommandDirAttrs {
        uid: meta.uid(),
        mode: meta.mode(),
    })
}

#[cfg(windows)]
fn check_parent(program: &str) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    let parent = Path::new(program)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .context("Managed dialer command must have a parent folder")?;
    let meta = std::fs::symlink_metadata(parent)
        .with_context(|| format!("Managed dialer command folder {parent:?} cannot be read"))?;
    ensure!(
        meta.file_type().is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Managed dialer command folder must be a directory"
    );
    match terminator_sys::policy_path_trust(parent) {
        Ok(()) => Ok(()),
        Err(terminator_sys::PolicyTrustError::Owner) => {
            anyhow::bail!("Managed dialer command folder must be owned by an administrator")
        }
        Err(terminator_sys::PolicyTrustError::Writable) => {
            anyhow::bail!("Managed dialer command folder must not be writable by other users")
        }
        Err(terminator_sys::PolicyTrustError::Unreadable) => {
            anyhow::bail!("Managed dialer command folder security cannot be read")
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn check_parent(_program: &str) -> Result<()> {
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn checked_descriptor_runs_through_proc_self_fd() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("dialer.sh");
        std::fs::write(&script, "#!/bin/sh\nprintf '%s %s\\n' \"$1\" \"$2\"\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let file = File::open(&script).unwrap();
        let proc_path = proc_path(&file);
        assert!(proc_path.is_some(), "/proc/self/fd must be available");
        let managed = ManagedCommand { file, proc_path };
        let mut command = managed.command(script.to_str().unwrap()).unwrap();
        command.arg("relay.test").arg("443");
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "relay.test 443"
        );
    }
}
