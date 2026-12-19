//! Safe extraction of a plugin `.zip`: a path that is absolute or has
//! `..`, a link, or an entry over the size limits refuses the whole file.
use crate::install::{Budget, InstallError, MAX_DEPTH, MAX_ENTRIES, MAX_TOTAL_BYTES};
use std::path::{Component, Path, PathBuf};

/// The checked relative path of entry `name`.
fn entry_path(name: &str) -> Result<PathBuf, InstallError> {
    let unsafe_name = || InstallError::Unsafe(name.to_owned());
    if name.is_empty() || name.starts_with(['/', '\\']) || name.contains(['\\', '\0', ':']) {
        return Err(unsafe_name());
    }
    let path = PathBuf::from(name);
    let mut depth = 0_usize;
    for part in path.components() {
        match part {
            Component::Normal(_) => depth = depth.saturating_add(1),
            Component::CurDir => {}
            _ => return Err(unsafe_name()),
        }
    }
    if depth == 0 {
        return Err(unsafe_name());
    }
    if depth > MAX_DEPTH.saturating_add(1) {
        return Err(InstallError::TooLarge);
    }
    Ok(path)
}

/// Extract `file` into the empty folder `dest`.
pub(crate) fn extract(file: &Path, dest: &Path, budget: &mut Budget) -> Result<(), InstallError> {
    if std::fs::metadata(file)?.len() > MAX_TOTAL_BYTES {
        return Err(InstallError::TooLarge);
    }
    let zip_error = |error: zip::result::ZipError| InstallError::Zip(error.to_string());
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file)?).map_err(zip_error)?;
    if archive.len() > MAX_ENTRIES {
        return Err(InstallError::TooLarge);
    }
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(zip_error)?;
        let name = entry.name().map_err(zip_error)?.into_owned();
        if entry.is_symlink() {
            return Err(InstallError::Link(name));
        }
        let rel = entry_path(&name)?;
        // The library's own check, too.
        if entry.enclosed_name().is_none() {
            return Err(InstallError::Unsafe(name));
        }
        let target = dest.join(&rel);
        if entry.is_dir() {
            budget.entry()?;
            std::fs::create_dir_all(&target)?;
        } else if entry.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            budget.write(&mut entry, &target)?;
        } else {
            return Err(InstallError::Unsafe(name));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "zip_path_properties.rs"]
mod path_properties;
