//! `cargo xtask sbom`: generate CycloneDX SBOMs for every workspace member
//! with `cargo-cyclonedx`, check that they are CycloneDX JSON, and keep them
//! in one output folder (default `target/sbom`). Only the exact
//! `<package>.cdx.json` file beside each workspace member `Cargo.toml` is
//! touched; unrelated files are never scanned or deleted.
use crate::harness;
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashSet;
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
    let metadata: serde_json::Value = serde_json::from_str(
        &xshell::cmd!(shell, "cargo metadata --no-deps --format-version 1").read()?,
    )
    .context("cargo metadata did not return JSON")?;
    let expected = expected_sbom_paths(&metadata)?;
    ensure!(!expected.is_empty(), "Workspace has no SBOM members");
    for old in &expected {
        remove_regular(old)?;
    }
    xshell::cmd!(
        shell,
        "cargo cyclonedx --format json --all-features --spec-version 1.5"
    )
    .run()?;
    let destination = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join("target/sbom"));
    std::fs::create_dir_all(&destination)?;
    for path in &expected {
        let meta = std::fs::symlink_metadata(path)
            .with_context(|| format!("Expected SBOM was not created: {}", path.display()))?;
        ensure!(
            meta.file_type().is_file(),
            "SBOM output is not a regular file: {}",
            path.display()
        );
        let bytes = std::fs::read(path)?;
        let json: serde_json::Value = serde_json::from_slice(&bytes)
            .with_context(|| format!("Generated SBOM is not JSON: {}", path.display()))?;
        ensure!(
            json.get("bomFormat").and_then(|value| value.as_str()) == Some("CycloneDX"),
            "Generated SBOM is not CycloneDX: {}",
            path.display()
        );
        ensure!(
            json.get("specVersion").and_then(|value| value.as_str()) == Some("1.5"),
            "Generated SBOM is not CycloneDX 1.5: {}",
            path.display()
        );
        let name = path.file_name().context("SBOM file has no name")?;
        let target = destination.join(name);
        match std::fs::symlink_metadata(&target) {
            Ok(meta) => ensure!(
                meta.file_type().is_file(),
                "Refusing to overwrite non-regular SBOM output: {}",
                target.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        std::fs::copy(path, &target)?;
    }
    for path in &expected {
        remove_regular(path)?;
    }
    println!(
        "{} CycloneDX 1.5 SBOM files: {}",
        expected.len(),
        destination.display()
    );
    Ok(())
}

/// Exact `<manifest dir>/<package>.cdx.json` paths for workspace members.
fn expected_sbom_paths(metadata: &serde_json::Value) -> Result<Vec<PathBuf>> {
    let members: HashSet<&str> = metadata
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .context("cargo metadata has no workspace_members")?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let mut paths = Vec::new();
    for package in metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .context("cargo metadata has no packages")?
    {
        let Some(id) = package.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if !members.contains(id) {
            continue;
        }
        let name = package
            .get("name")
            .and_then(serde_json::Value::as_str)
            .context("workspace package has no name")?;
        let manifest = package
            .get("manifest_path")
            .and_then(serde_json::Value::as_str)
            .context("workspace package has no manifest_path")?;
        let dir = Path::new(manifest)
            .parent()
            .context("workspace manifest has no folder")?;
        paths.push(dir.join(format!("{name}.cdx.json")));
    }
    paths.sort();
    Ok(paths)
}

/// Removes one generated SBOM path; a missing file is fine, any non-regular
/// file (such as a symlink) is refused and left untouched.
fn remove_regular(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {
            std::fs::remove_file(path)?;
            Ok(())
        }
        Ok(_) => bail!(
            "Refusing to touch non-regular SBOM path: {}",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_workspace_member_sbom_paths_are_selected() {
        let metadata = serde_json::json!({
            "workspace_members": ["pkg-a 0.1.0 (path+file:///ws/a)"],
            "packages": [
                {
                    "id": "pkg-a 0.1.0 (path+file:///ws/a)",
                    "name": "pkg-a",
                    "manifest_path": "/ws/a/Cargo.toml"
                },
                {
                    "id": "dep 0.1.0 (registry+https://x)",
                    "name": "dep",
                    "manifest_path": "/ws/vendor/dep/Cargo.toml"
                }
            ]
        });
        let paths = expected_sbom_paths(&metadata).unwrap();
        assert_eq!(paths, vec![PathBuf::from("/ws/a/pkg-a.cdx.json")]);
    }

    #[test]
    fn removal_refuses_symlinks_and_ignores_nested_user_files() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim.json");
        std::fs::write(&victim, b"keep").unwrap();
        #[cfg(unix)]
        {
            let link = dir.path().join("pkg-a.cdx.json");
            std::os::unix::fs::symlink(&victim, &link).unwrap();
            assert!(remove_regular(&link).is_err());
            assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        }
        let nested = dir.path().join("docs").join("pkg-a.cdx.json");
        std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
        std::fs::write(&nested, b"user").unwrap();
        let metadata = serde_json::json!({
            "workspace_members": ["pkg-a 0.1.0 (path+file:///ws)"],
            "packages": [{
                "id": "pkg-a 0.1.0 (path+file:///ws)",
                "name": "pkg-a",
                "manifest_path": dir.path().join("Cargo.toml").display().to_string()
            }]
        });
        let paths = expected_sbom_paths(&metadata).unwrap();
        assert!(!paths.contains(&nested));
        assert!(nested.exists());
    }
}
