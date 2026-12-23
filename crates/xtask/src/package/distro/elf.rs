//! The shared libraries and symbol versions that the packaged programs link,
//! read from their ELF headers, so package requirements follow the build
//! machine (its glibc sets the oldest system that can run the package).
use super::Entry;
use anyhow::{Context, Result};
use std::collections::BTreeSet;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Needs {
    /// Linked libraries, for example `libgtk-3.so.0`.
    pub(super) libraries: BTreeSet<String>,
    /// Library and symbol version, for example `libc.so.6`, `GLIBC_2.39`.
    pub(super) versions: BTreeSet<(String, String)>,
}

impl Needs {
    /// The newest glibc symbol version, for example `(2, 39)`.
    pub(super) fn glibc(&self) -> Option<(u32, u32)> {
        self.versions
            .iter()
            .filter_map(|(_, version)| {
                let mut parts = version.strip_prefix("GLIBC_")?.split('.');
                Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
            })
            .max()
    }
}

/// What every ELF program of the package links; other files add nothing.
pub(super) fn needs(entries: &[Entry]) -> Result<Needs> {
    let mut needs = Needs::default();
    for entry in entries {
        let Entry::File {
            source,
            mode: 0o755,
            ..
        } = entry
        else {
            continue;
        };
        let bytes = std::fs::read(source)?;
        if !bytes.starts_with(goblin::elf::header::ELFMAG) {
            continue;
        }
        let elf = goblin::elf::Elf::parse(&bytes)
            .with_context(|| format!("Read ELF headers of {}", source.display()))?;
        needs
            .libraries
            .extend(elf.libraries.iter().map(|name| (*name).to_owned()));
        for file in elf.verneed.iter().flat_map(|section| section.iter()) {
            let library = elf.dynstrtab.get_at(file.vn_file).unwrap_or_default();
            for version in &file {
                let name = elf.dynstrtab.get_at(version.vna_name).unwrap_or_default();
                needs.versions.insert((library.to_owned(), name.to_owned()));
            }
        }
    }
    Ok(needs)
}
