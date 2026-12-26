//! Search for installed programs on PATH and in the usual install folders.
use std::path::{Path, PathBuf};

/// Find an executable without invoking a shell. Include standard GUI-launch paths.
pub fn find_executable(program: &str) -> Option<PathBuf> {
    // Settings fields are typed by hand, so accept a leading `~/`.
    if let Some(rest) = program.strip_prefix("~/") {
        let base = directories::BaseDirs::new()?;
        let path = base.home_dir().join(rest);
        return is_executable_file(&path).then_some(path);
    }
    let mut paths = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    paths.extend(install_dirs());
    find_executable_in(program, &paths)
}
/// Folders where tools and agent CLIs usually are. An app that the desktop
/// starts does not have them on its PATH.
#[must_use]
pub fn install_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin", "/bin", "/usr/bin"]
        .map(PathBuf::from)
        .to_vec();
    if let Some(base) = directories::BaseDirs::new() {
        dirs.extend(
            [".local/bin", ".cargo/bin", ".opencode/bin", ".grok/bin"]
                .map(|p| base.home_dir().join(p)),
        );
    }
    dirs
}
/// Windows executable search stems for `program`: the name itself when it
/// already carries an extension, otherwise the name plus each `PATHEXT`
/// extension (`.exe`, `.bat`, ...). Plain `PATH` entries never include the
/// extension, so `nvim` must match `nvim.exe`.
#[cfg(windows)]
fn windows_candidate_names(program: &str) -> Vec<String> {
    if Path::new(program).extension().is_some() {
        return vec![program.to_owned()];
    }
    let extensions = std::env::var_os("PATHEXT")
        .map(|value| {
            std::env::split_paths(&value)
                .filter_map(|p| {
                    let ext = p.to_str()?.trim().to_owned();
                    (!ext.is_empty()).then_some(ext)
                })
                .collect::<Vec<_>>()
        })
        .filter(|exts| !exts.is_empty())
        .unwrap_or_else(|| {
            [".COM", ".EXE", ".BAT", ".CMD"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        });
    extensions
        .iter()
        .map(|ext| format!("{program}{ext}"))
        .collect()
}

/// `program` in `paths`, in order.
#[must_use]
pub fn find_executable_in(program: &str, paths: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates: Vec<PathBuf> = if program.contains('/') || program.contains('\\') {
        windows_candidate_names(program)
            .into_iter()
            .map(PathBuf::from)
            .collect()
    } else {
        paths
            .iter()
            .flat_map(|p| {
                windows_candidate_names(program)
                    .into_iter()
                    .map(|name| p.join(name))
            })
            .collect()
    };
    #[cfg(not(windows))]
    let candidates = if program.contains('/') {
        vec![PathBuf::from(program)]
    } else {
        paths.iter().map(|p| p.join(program)).collect()
    };
    candidates.into_iter().find(|p| is_executable_file(p))
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| {
        if !m.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            m.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        {
            true
        }
    })
}
