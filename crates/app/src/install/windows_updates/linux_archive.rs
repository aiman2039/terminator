//! Linux release archive verification, extraction and atomic folder swap.
use super::FEED_REPO;
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Largest release archive accepted (the published tarball is about 140 MiB).
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
/// Largest extracted tree accepted.
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_CHECKSUMS_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const STALE_AFTER: Duration = Duration::from_secs(3600);

pub(super) struct StagedUpdate {
    pub(super) version: String,
    pub(super) temp: tempfile::TempDir,
    pub(super) root: PathBuf,
}

pub(super) fn expected_asset(version: &str) -> String {
    format!("terminator-{version}{}", super::platform_asset_suffix())
}

fn release_url(version: &str, file: &str) -> String {
    format!("https://github.com/{FEED_REPO}/releases/download/{version}/{file}")
}

pub(super) fn validate_release_url(url: &str, version: &str) -> Result<String> {
    let asset = expected_asset(version);
    ensure!(
        url == release_url(version, &asset),
        "Release archive URL is not the published Linux archive"
    );
    Ok(asset)
}

pub(super) fn expected_checksum(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        let name = name.trim().trim_start_matches('*').trim_start_matches("./");
        (name == asset && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| sum.to_ascii_lowercase())
    })
}

/// Downloads and extracts the release archive into a staging folder beside
/// the install folder; nothing installed is changed here.
pub(super) fn stage_update(url: &str, version: &str, root: &Path) -> Result<tempfile::TempDir> {
    let asset = validate_release_url(url, version)?;
    let parent = root.parent().context("Install folder has no parent")?;
    ensure!(
        terminator_sys::can_write_dir(parent),
        "Install folder is not writable"
    );
    cleanup_stale(parent);
    let archive = tempfile::Builder::new()
        .prefix(".terminator-update-download-")
        .suffix(".tar.gz")
        .tempfile_in(parent)
        .context("Cannot create update download file")?;
    download_verified(url, version, &asset, archive.path())?;
    let staging = tempfile::Builder::new()
        .prefix(".terminator-update-")
        .tempdir_in(parent)
        .context("Cannot create update staging folder")?;
    extract(archive.path(), staging.path())?;
    validate_install_dir(&staging.path().join("terminator"))?;
    Ok(staging)
}

fn cleanup_stale(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !(name.starts_with(".terminator-update-") || name.starts_with(".terminator-backup-")) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let stale = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= STALE_AFTER);
        if !stale {
            continue;
        }
        if metadata.is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        } else {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Replaces the install folder with the staged archive and returns the new
/// GUI executable. The exchange is atomic on supported kernels; a failed
/// fallback rename restores the old folder.
pub(super) fn apply_staged_update(staged: &StagedUpdate) -> Result<PathBuf> {
    let new_root = staged.temp.path().join("terminator");
    validate_install_dir(&new_root)?;
    validate_install_dir(&staged.root)?;
    let parent = staged
        .root
        .parent()
        .context("Install folder has no parent")?;
    ensure!(
        terminator_sys::can_write_dir(parent),
        "Install folder is not writable"
    );
    match terminator_sys::rename_exchange(&staged.root, &new_root) {
        Ok(()) => Ok(staged.root.join(terminator_core::exe_name("terminator"))),
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(libc::ENOSYS | libc::EINVAL | libc::ENOTSUP)
            ) =>
        {
            swap_by_rename(&staged.root, &new_root, parent)
        }
        Err(error) => Err(error).context("Cannot swap the install folder"),
    }
}

fn swap_by_rename(root: &Path, new_root: &Path, parent: &Path) -> Result<PathBuf> {
    let backup = parent.join(format!(".terminator-backup-{}", terminator_core::id()));
    fs::rename(root, &backup).context("Cannot move the old install folder aside")?;
    if let Err(error) = fs::rename(new_root, root) {
        if let Err(rollback) = fs::rename(&backup, root) {
            return Err(error).context(format!(
                "Cannot install the update files and could not restore the old folder; \
                 old files are at {} ({rollback})",
                backup.display()
            ));
        }
        return Err(error).context("Cannot install the update files");
    }
    let _ = fs::remove_dir_all(&backup);
    Ok(root.join(terminator_core::exe_name("terminator")))
}

pub(super) fn validate_install_dir(dir: &Path) -> Result<()> {
    for required in [
        "terminator",
        "terminator-daemon",
        "terminator-hook",
        "terminator.desktop",
    ] {
        ensure!(
            dir.join(required).is_file(),
            "Update archive is missing {required}"
        );
    }
    for required in ["terminator", "terminator-daemon", "terminator-hook"] {
        let mode = fs::metadata(dir.join(required))?.permissions().mode();
        ensure!(
            mode & 0o111 != 0,
            "Update archive {required} is not executable"
        );
    }
    Ok(())
}

pub(super) fn extract(archive: &Path, destination: &Path) -> Result<()> {
    let file = File::open(archive).context("Cannot open update archive")?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(decoder);
    let mut total = 0u64;
    let mut entries = 0usize;
    for entry in tar.entries().context("Cannot read update archive")? {
        let mut entry = entry.context("Cannot read update archive entry")?;
        entries = entries.saturating_add(1);
        ensure!(entries <= MAX_ENTRIES, "Update archive has too many files");
        let kind = entry.header().entry_type();
        ensure!(
            matches!(kind, tar::EntryType::Regular | tar::EntryType::Directory),
            "Update archive has an unsupported entry"
        );
        let path = entry
            .path()
            .context("Cannot read update archive path")?
            .into_owned();
        validate_entry_path(&path)?;
        let size = entry
            .header()
            .size()
            .context("Cannot read update archive size")?;
        total = total
            .checked_add(size)
            .context("Update archive is too large")?;
        ensure!(total <= MAX_EXTRACTED_BYTES, "Update archive is too large");
        let executable = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
        let target = destination.join(&path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        ensure!(
            entry
                .unpack_in(destination)
                .context("Cannot extract update archive")?,
            "Update archive entry escaped its folder"
        );
        let mode = if kind == tar::EntryType::Directory || executable {
            0o755
        } else {
            0o644
        };
        fs::set_permissions(&target, fs::Permissions::from_mode(mode))?;
    }
    ensure!(entries > 0, "Update archive is empty");
    Ok(())
}

fn validate_entry_path(path: &Path) -> Result<()> {
    let mut components = path.components();
    match components.next() {
        Some(Component::Normal(name)) if name == "terminator" => {}
        _ => bail!("Update archive entry is outside its folder"),
    }
    for component in components {
        match component {
            Component::Normal(_) => {}
            _ => bail!("Update archive contains an invalid path"),
        }
    }
    Ok(())
}

fn download_verified(url: &str, version: &str, asset: &str, destination: &Path) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Cannot start the update downloader")?;
    runtime.block_on(download_verified_async(url, version, asset, destination))
}

async fn download_verified_async(
    url: &str,
    version: &str,
    asset: &str,
    destination: &Path,
) -> Result<()> {
    let client = update_client()?;
    let mut response = client
        .get(release_url(version, "SHA256SUMS.txt"))
        .send()
        .await
        .context("Cannot download SHA256SUMS.txt")?
        .error_for_status()
        .context("SHA256SUMS.txt download failed")?;
    if let Some(length) = response.content_length() {
        ensure!(
            length <= MAX_CHECKSUMS_BYTES as u64,
            "SHA256SUMS.txt is too large"
        );
    }
    let mut checksums = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .context("Cannot read SHA256SUMS.txt")?
    {
        ensure!(
            checksums.len().saturating_add(chunk.len()) <= MAX_CHECKSUMS_BYTES,
            "SHA256SUMS.txt is too large"
        );
        checksums.extend_from_slice(&chunk);
    }
    let checksums = String::from_utf8(checksums).context("SHA256SUMS.txt is not UTF-8")?;
    let expected = expected_checksum(&checksums, asset)
        .context("SHA256SUMS.txt does not list the Linux archive")?;
    let mut response = client
        .get(url)
        .send()
        .await
        .context("Cannot download the update")?
        .error_for_status()
        .context("Update download failed")?;
    let mut file = File::create(destination).context("Cannot create update download file")?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    while let Some(chunk) = response.chunk().await.context("Update download broke")? {
        total = total
            .checked_add(chunk.len() as u64)
            .context("Update archive is too large")?;
        ensure!(total <= MAX_ARCHIVE_BYTES, "Update archive is too large");
        hasher.update(&chunk);
        file.write_all(&chunk)
            .context("Cannot write update download")?;
    }
    ensure!(total > 0, "Update download was empty");
    let mut actual = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = std::fmt::Write::write_fmt(&mut actual, format_args!("{byte:02x}"));
    }
    ensure!(
        actual == expected,
        "Update archive checksum does not match SHA256SUMS.txt"
    );
    Ok(())
}

fn update_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_mins(15))
        .user_agent(format!("terminator/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Cannot create update downloader")
}
