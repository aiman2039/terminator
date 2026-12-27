//! Names shared by the Linux packages, the package-manager templates and
//! the GUI update chip.
use std::path::Path;

/// Package, launcher and folder name for the Linux packages, the Homebrew
/// cask and the AUR package. Distinct from `terminator`, which Linux
/// distributions already use for another terminal emulator. Change it here.
pub const LINUX_PACKAGE_NAME: &str = "terminator-workspace";

/// GitHub repository that hosts release assets.
pub const RELEASE_REPO: &str = "aiman2039/terminator";

/// WinGet package identifier, also used for its manifest folder.
pub const WINGET_IDENTIFIER: &str = "aiman2039.Terminator";

/// The folder a `.deb`, `.rpm` or AUR package installs the GUI, daemon and
/// hook helper into, side by side.
#[must_use]
pub fn package_dir() -> String {
    format!("/usr/lib/{LINUX_PACKAGE_NAME}")
}

/// True when `exe` was installed by a package manager (`.deb`, `.rpm`, AUR,
/// Snap, Nix or Homebrew on Linux): that install updates through the package
/// manager only.
#[must_use]
pub fn package_managed(exe: &Path) -> bool {
    if exe.starts_with(package_dir()) || exe.starts_with("/snap/") || exe.starts_with("/nix/store/")
    {
        return true;
    }
    let components: Vec<_> = exe.components().collect();
    components.windows(2).any(|pair| {
        matches!(
            pair,
            [first, second]
                if first.as_os_str() == "Cellar"
                    && second.as_os_str() == LINUX_PACKAGE_NAME
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_package_folder_is_package_managed() {
        for path in [
            "/usr/lib/terminator-workspace/terminator",
            "/snap/terminator-workspace/123/usr/lib/terminator-workspace/terminator",
            "/nix/store/hash-terminator-workspace-1.2.3/lib/terminator-workspace/terminator",
            "/home/linuxbrew/.linuxbrew/Cellar/terminator-workspace/1.2.3/libexec/terminator",
        ] {
            assert!(package_managed(Path::new(path)), "{path}");
        }
        for path in [
            "/opt/terminator/terminator",
            "/usr/lib/terminator-workspace-old/terminator",
            "/home/linuxbrew/.linuxbrew/Cellar/other/1.2.3/bin/terminator",
        ] {
            assert!(!package_managed(Path::new(path)), "{path}");
        }
    }
}
