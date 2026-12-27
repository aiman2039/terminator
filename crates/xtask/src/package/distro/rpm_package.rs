//! `.rpm` with the pure-Rust `rpm` crate (gzip payload, unsigned).
use super::{Entry, Meta, SUMMARY, elf};
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;
use terminator_core::distribution::{LINUX_PACKAGE_NAME, RELEASE_REPO, package_dir};

/// Libraries that the GUI opens or dlopens at run time, so the ELF headers
/// do not list them.
const LOADED_AT_RUN_TIME: [&str; 19] = [
    "libfontconfig.so.1",
    "libxkbcommon.so.0",
    "libxkbcommon-x11.so.0",
    "libasound.so.2",
    "libGL.so.1",
    "libEGL.so.1",
    "libX11.so.6",
    "libX11-xcb.so.1",
    "libxcb.so.1",
    "libxcb-xkb.so.1",
    "libxcb-shape.so.0",
    "libxcb-xfixes.so.0",
    "libXi.so.6",
    "libXcursor.so.1",
    "libXrandr.so.2",
    "libXinerama.so.1",
    "libwayland-client.so.0",
    "libwayland-egl.so.1",
    "libdbus-1.so.3",
];

pub(super) fn file_name(meta: &Meta) -> String {
    format!(
        "{LINUX_PACKAGE_NAME}-{}-1.{}.rpm",
        meta.file_version(),
        meta.arch
    )
}

fn permissions(mode: u32) -> u16 {
    u16::try_from(mode & 0o7777).unwrap_or(0o644)
}

/// Library requirements in the form that `rpmbuild` writes. Fedora, RHEL and
/// openSUSE name the packages differently, but all provide these names.
pub(super) fn requirements(entries: &[Entry]) -> Result<Vec<String>> {
    let needs = elf::needs(entries)?;
    let libraries = needs.libraries.iter().map(String::as_str);
    Ok(libraries
        .chain(LOADED_AT_RUN_TIME)
        .map(|library| format!("{library}()(64bit)"))
        .chain(
            needs
                .versions
                .iter()
                .map(|(library, version)| format!("{library}({version})(64bit)")),
        )
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

/// The folders that belong to this package only. RPM removes a folder with the
/// package only when the package lists it.
fn own_folders(entries: &[Entry]) -> BTreeSet<&Path> {
    entries
        .iter()
        .flat_map(|entry| Path::new(entry.path()).ancestors().skip(1))
        .filter(|folder| folder.starts_with(package_dir()))
        .collect()
}

pub(super) fn write_rpm(entries: &[Entry], meta: &Meta, output: &Path) -> Result<()> {
    let mut builder = rpm::PackageBuilder::new(
        LINUX_PACKAGE_NAME,
        &meta.package_version(),
        "MIT",
        &meta.arch,
        SUMMARY,
    );
    builder
        .using_config(rpm::BuildConfig::default().compression(rpm::CompressionType::Gzip))
        .url(format!("https://github.com/{RELEASE_REPO}"))
        .description(format!(
            "GUI, session daemon and hook helper installed side by side in /usr/lib/{LINUX_PACKAGE_NAME}."
        ))
        .recommends(rpm::Dependency::any("neovim"))
        .recommends(rpm::Dependency::any("git"));
    for requirement in requirements(entries)? {
        builder.requires(rpm::Dependency::any(requirement));
    }
    for folder in own_folders(entries) {
        builder.with_dir_entry(rpm::FileOptions::dir(folder.to_string_lossy()))?;
    }
    for entry in entries {
        match entry {
            Entry::File { path, source, mode } => {
                builder.with_file(
                    source,
                    rpm::FileOptions::new(path.as_str()).permissions(permissions(*mode)),
                )?;
            }
            Entry::Data { path, bytes, mode } => {
                builder.with_file_contents(
                    bytes.clone(),
                    rpm::FileOptions::new(path.as_str()).permissions(permissions(*mode)),
                )?;
            }
            Entry::Symlink { path, target } => {
                builder.with_symlink(rpm::FileOptions::symlink(path.as_str(), target.as_str()))?;
            }
        }
    }
    builder.build()?.write_file(output)?;
    Ok(())
}
