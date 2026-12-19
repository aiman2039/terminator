//! `cargo xtask sbom`: generate CycloneDX SBOMs for every workspace member
//! with `cargo-cyclonedx`, check that they are CycloneDX JSON, and keep them
//! in one output folder (default `target/sbom`). The crate folders stay
//! clean.
use crate::harness;
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

pub fn run(output: Option<&Path>) -> Result<()> {
    let root = harness::root();
    let shell = xshell::Shell::new()?;
    shell.change_dir(&root);
    let installed = xshell::cmd!(shell, "cargo cyclonedx --version")
        .quiet()
        .ignore_stderr()
        .read()
        .is_ok();
    ensure!(
        installed,
        "cargo-cyclonedx is required; install with: cargo install cargo-cyclonedx --locked"
    );
    for old in find_sboms(&root)? {
        std::fs::remove_file(&old)?;
    }
    xshell::cmd!(
        shell,
        "cargo cyclonedx --format json --all-features --spec-version 1.5"
    )
    .run()?;
    let generated = find_sboms(&root)?;
    ensure!(
        !generated.is_empty(),
        "cargo-cyclonedx produced no SBOM files"
    );
    let destination = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join("target/sbom"));
    std::fs::create_dir_all(&destination)?;
    for file in &generated {
        let bytes = std::fs::read(file)?;
        let json: serde_json::Value = serde_json::from_slice(&bytes)
            .with_context(|| format!("Generated SBOM is not JSON: {}", file.display()))?;
        ensure!(
            json.get("bomFormat").and_then(|value| value.as_str()) == Some("CycloneDX"),
            "Generated SBOM is not CycloneDX: {}",
            file.display()
        );
        ensure!(
            json.get("specVersion").and_then(|value| value.as_str()) == Some("1.5"),
            "Generated SBOM is not CycloneDX 1.5: {}",
            file.display()
        );
        let name = file.file_name().context("SBOM file has no name")?;
        std::fs::copy(file, destination.join(name))?;
    }
    for file in &generated {
        std::fs::remove_file(file)?;
    }
    println!(
        "{} CycloneDX 1.5 SBOM files: {}",
        generated.len(),
        destination.display()
    );
    Ok(())
}

fn find_sboms(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    collect(dir, &mut found)?;
    found.sort();
    Ok(found)
}

fn collect(dir: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if matches!(
                name,
                "target" | ".git" | "node_modules" | "DerivedData" | ".claude"
            ) {
                continue;
            }
            collect(&path, found)?;
        } else if name.ends_with(".cdx.json") {
            found.push(path);
        }
    }
    Ok(())
}
