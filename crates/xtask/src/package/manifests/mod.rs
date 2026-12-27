//! Fills the package-manager templates in `packaging/` for one release from
//! its `SHA256SUMS.txt`. Writes local files only: nothing is published,
//! tapped, pushed or uploaded.
use crate::harness::root;
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use terminator_core::distribution::{LINUX_PACKAGE_NAME, RELEASE_REPO, WINGET_IDENTIFIER};

/// Release asset names, as `docs/RELEASING.md` lists them. The flag marks
/// assets that Windows builds can omit on a best-effort release.
fn assets(version: &str) -> [(&'static str, String, bool); 7] {
    [
        ("MACOS", format!("terminator-v{version}-macos.dmg"), false),
        (
            "LINUX_X86_64",
            format!("terminator-v{version}-x86_64-unknown-linux-gnu.tar.gz"),
            false,
        ),
        (
            "LINUX_AARCH64",
            format!("terminator-v{version}-aarch64-unknown-linux-gnu.tar.gz"),
            false,
        ),
        (
            "WINDOWS_SETUP",
            format!("terminator-v{version}-x86_64-pc-windows-msvc-setup.exe"),
            true,
        ),
        (
            "WINDOWS_ZIP",
            format!("terminator-v{version}-x86_64-pc-windows-msvc.zip"),
            true,
        ),
        (
            "LINUX_X86_64_PORTABLE",
            format!("terminator-v{version}-x86_64-unknown-linux-gnu-portable.tar.gz"),
            false,
        ),
        (
            "LINUX_AARCH64_PORTABLE",
            format!("terminator-v{version}-aarch64-unknown-linux-gnu-portable.tar.gz"),
            false,
        ),
    ]
}

/// GitHub Pages URL for this repository, overridable by the caller.
fn default_repo_url() -> String {
    let (owner, repo) = RELEASE_REPO
        .split_once('/')
        .unwrap_or((RELEASE_REPO, "terminator"));
    format!("https://{owner}.github.io/{repo}")
}

/// `sha256  name` lines (as `sha256sum` writes them) by file name.
pub(super) fn checksums(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (sum, name) = line.split_once(char::is_whitespace)?;
            // The release workflow runs `sha256sum ./*.dmg ...`, so names
            // carry a `./` prefix.
            let name = name.trim().trim_start_matches('*').trim_start_matches("./");
            (sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (name.to_owned(), sum.to_ascii_lowercase()))
        })
        .collect()
}

/// The placeholder values for one release. Returns whether the Windows
/// assets were present too.
pub(super) fn values(
    version: &str,
    sums: &BTreeMap<String, String>,
    repo_url: &str,
) -> Result<(Vec<(String, String)>, bool)> {
    let parsed = semver::Version::parse(version).context("Version must be MAJOR.MINOR.PATCH")?;
    ensure!(
        parsed.pre.is_empty() && parsed.build.is_empty(),
        "Version must be a stable MAJOR.MINOR.PATCH release"
    );
    let mut values = vec![
        ("PACKAGE".to_owned(), LINUX_PACKAGE_NAME.to_owned()),
        ("VERSION".to_owned(), version.to_owned()),
        ("WINGET_ID".to_owned(), WINGET_IDENTIFIER.to_owned()),
        (
            "HOMEPAGE".to_owned(),
            format!("https://github.com/{RELEASE_REPO}"),
        ),
        (
            "REPO_URL".to_owned(),
            repo_url.trim_end_matches('/').to_owned(),
        ),
    ];
    let assets = assets(version);
    let windows_present = assets
        .iter()
        .filter(|(_, _, windows)| *windows)
        .any(|(_, asset, _)| sums.contains_key(asset));
    if windows_present {
        for (key, asset, windows) in &assets {
            if *windows && !sums.contains_key(asset) {
                bail!("SHA256SUMS has only one Windows asset; include both ({key}: {asset})");
            }
        }
    }
    for (key, asset, windows) in assets {
        if windows && !windows_present {
            continue;
        }
        let sum = sums
            .get(&asset)
            .with_context(|| format!("SHA256SUMS lacks {asset}"))?;
        values.push((
            format!("{key}_URL"),
            format!("https://github.com/{RELEASE_REPO}/releases/download/v{version}/{asset}"),
        ));
        values.push((format!("{key}_SHA256"), sum.clone()));
    }
    Ok((values, windows_present))
}

/// Replaces every `@KEY@`; refuses a template with a placeholder left.
pub(super) fn fill(template: &str, values: &[(String, String)]) -> Result<String> {
    let mut text = template.to_owned();
    for (key, value) in values {
        text = text.replace(&format!("@{key}@"), value);
    }
    let left = text.split('@').skip(1).step_by(2).find(|word| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    });
    if let Some(word) = left {
        bail!("Template placeholder @{word}@ has no value");
    }
    Ok(text)
}

struct Template {
    source: &'static str,
    target: String,
    windows: bool,
}

/// Manifest folder for the WinGet identifier: first letter, publisher, package.
fn winget_dir(version: &str) -> String {
    let (publisher, package) = WINGET_IDENTIFIER
        .split_once('.')
        .unwrap_or((WINGET_IDENTIFIER, "Terminator"));
    let first = publisher.get(..1).unwrap_or(publisher);
    format!(
        "winget/manifests/{}/{publisher}/{package}/{version}",
        first.to_ascii_lowercase()
    )
}

/// The templates and the file name each one is written as.
fn templates(version: &str) -> Vec<Template> {
    let winget = winget_dir(version);
    let template = |source, target: &str, windows| Template {
        source,
        target: target.to_owned(),
        windows,
    };
    vec![
        template(
            "homebrew/terminator-workspace.rb.in",
            "terminator-workspace.rb",
            false,
        ),
        template(
            "homebrew/terminator-workspace-linux.rb.in",
            "terminator-workspace-linux.rb",
            false,
        ),
        template("aur/PKGBUILD.in", "PKGBUILD", false),
        template("aur/.SRCINFO.in", ".SRCINFO", false),
        template(
            "winget/aiman2039.Terminator.version.yaml.in",
            &format!("{winget}/{WINGET_IDENTIFIER}.yaml"),
            true,
        ),
        template(
            "winget/aiman2039.Terminator.installer.yaml.in",
            &format!("{winget}/{WINGET_IDENTIFIER}.installer.yaml"),
            true,
        ),
        template(
            "winget/aiman2039.Terminator.locale.en-US.yaml.in",
            &format!("{winget}/{WINGET_IDENTIFIER}.locale.en-US.yaml"),
            true,
        ),
        template(
            "scoop/terminator-workspace.json.in",
            "scoop/terminator-workspace.json",
            true,
        ),
        template(
            "chocolatey/terminator-workspace.nuspec.in",
            "chocolatey/terminator-workspace.nuspec",
            true,
        ),
        template(
            "chocolatey/tools/chocolateyinstall.ps1.in",
            "chocolatey/tools/chocolateyinstall.ps1",
            true,
        ),
        template(
            "chocolatey/tools/chocolateyuninstall.ps1.in",
            "chocolatey/tools/chocolateyuninstall.ps1",
            true,
        ),
        template(
            "apt/terminator-workspace.list.in",
            "apt/terminator-workspace.list",
            false,
        ),
        template(
            "apt/terminator-workspace-portable.list.in",
            "apt/terminator-workspace-portable.list",
            false,
        ),
        template(
            "rpm/terminator-workspace.repo.in",
            "rpm/terminator-workspace.repo",
            false,
        ),
        template(
            "rpm/terminator-workspace-portable.repo.in",
            "rpm/terminator-workspace-portable.repo",
            false,
        ),
        template("snap/snapcraft.yaml.in", "snap/snapcraft.yaml", false),
    ]
}

/// Writes every manifest template into `output`; `repo_url` selects the
/// package-repository base URL.
pub fn run(
    version: &str,
    sums: &Path,
    output: Option<PathBuf>,
    repo_url: Option<String>,
) -> Result<()> {
    let sums = checksums(&std::fs::read_to_string(sums).context("Read SHA256SUMS")?);
    let repo_url = repo_url.unwrap_or_else(default_repo_url);
    let (values, windows) = values(version, &sums, &repo_url)?;
    let output = output.unwrap_or_else(|| root().join("target/package/manifests"));
    std::fs::create_dir_all(&output)?;
    for template in templates(version) {
        if template.windows && !windows {
            continue;
        }
        let source = root().join("packaging").join(template.source);
        let text = fill(&std::fs::read_to_string(&source)?, &values)?;
        ensure!(!text.is_empty(), "Empty template {}", source.display());
        let target = output.join(&template.target);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, text)?;
        println!("{}", target.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
