#![allow(clippy::unwrap_used, reason = "test fixtures build tar archives")]
use super::super::linux_archive::{
    apply_staged_update, expected_asset, expected_checksum, extract, validate_install_dir,
    validate_release_url,
};
use super::*;
use std::os::unix::fs::PermissionsExt as _;

fn install(root: &Path) {
    fs::create_dir_all(root).unwrap();
    for name in ["terminator", "terminator-daemon", "terminator-hook"] {
        let path = root.join(name);
        fs::write(&path, name).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(root.join("terminator.desktop"), "[Desktop Entry]\n").unwrap();
}

fn archive_modes(entries: &[(&str, &[u8], u32)]) -> tempfile::NamedTempFile {
    let file = tempfile::NamedTempFile::new().unwrap();
    let encoder =
        flate2::write::GzEncoder::new(file.reopen().unwrap(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(encoder);
    for (path, bytes, mode) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        tar.append_data(&mut header, *path, *bytes).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap();
    file
}

fn archive(entries: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
    let with_modes: Vec<_> = entries
        .iter()
        .map(|(path, bytes)| (*path, *bytes, 0o755))
        .collect();
    archive_modes(&with_modes)
}

fn required(root: &str) -> Vec<(String, Vec<u8>)> {
    ["terminator", "terminator-daemon", "terminator-hook"]
        .into_iter()
        .map(|name| (format!("{root}/{name}"), b"new".to_vec()))
        .chain([(format!("{root}/terminator.desktop"), b"desktop".to_vec())])
        .collect()
}

#[test]
fn package_manager_and_other_layouts_are_not_archive_installs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("terminator-workspace");
    install(&root);
    assert_eq!(
        archive_install(&root.join("terminator")),
        Some(root.clone())
    );
    fs::remove_file(root.join("terminator.desktop")).unwrap();
    assert_eq!(archive_install(&root.join("terminator")), None);
    assert_eq!(
        archive_install(Path::new("/usr/lib/terminator-workspace/terminator")),
        None
    );
}

#[test]
fn staged_archive_replaces_the_install_folder_only_on_commit() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("terminator-workspace");
    install(&root);
    let entries = required("terminator");
    let refs: Vec<_> = entries
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let file = archive(&refs);
    let staging = tempfile::Builder::new()
        .prefix(".terminator-update-")
        .tempdir_in(parent.path())
        .unwrap();
    extract(file.path(), staging.path()).unwrap();
    validate_install_dir(&staging.path().join("terminator")).unwrap();
    let staged = StagedUpdate {
        version: "v9999.0.0".into(),
        temp: staging,
        root: root.clone(),
    };
    assert_eq!(fs::read(root.join("terminator")).unwrap(), b"terminator");
    let exe = apply_staged_update(&staged).unwrap();
    assert_eq!(exe, root.join("terminator"));
    assert_eq!(fs::read(root.join("terminator")).unwrap(), b"new");
    drop(staged);
    assert!(fs::read_dir(parent.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".terminator-")
    }));
}

#[test]
fn extraction_refuses_traversal_and_links_and_sanitizes_modes() {
    let entries = required("terminator");
    let refs: Vec<_> = entries
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let file = archive(&refs);
    let extracted = tempfile::tempdir().unwrap();
    extract(file.path(), extracted.path()).unwrap();
    assert!(validate_install_dir(&extracted.path().join("terminator")).is_ok());
    let mode = fs::metadata(extracted.path().join("terminator/terminator"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);

    let mut entries = required("terminator");
    entries.push(("terminator/README.md".into(), b"readme".to_vec()));
    let modes: Vec<_> = entries
        .iter()
        .map(|(path, bytes)| {
            let mode = if path.ends_with("README.md") {
                0o666
            } else {
                0o755
            };
            (path.as_str(), bytes.as_slice(), mode)
        })
        .collect();
    let file = archive_modes(&modes);
    let extracted = tempfile::tempdir().unwrap();
    extract(file.path(), extracted.path()).unwrap();
    let mode = fs::metadata(extracted.path().join("terminator/README.md"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);

    let bad_tar = tempfile::NamedTempFile::new().unwrap();
    let enc = flate2::write::GzEncoder::new(bad_tar.reopen().unwrap(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(enc);
    let mut header = tar::Header::new_gnu();
    header.set_size(1);
    header.set_mode(0o755);
    header.set_entry_type(tar::EntryType::Regular);
    {
        let gnu = header.as_gnu_mut().unwrap();
        let name = b"terminator/../escape";
        gnu.name[..name.len()].copy_from_slice(name);
    }
    header.set_cksum();
    builder.append(&header, b"x".as_slice()).unwrap();
    builder.into_inner().unwrap().finish().unwrap();
    let dest = tempfile::tempdir().unwrap();
    assert!(extract(bad_tar.path(), dest.path()).is_err());
    assert!(!dest.path().join("escape").exists());

    let tar_file = tempfile::NamedTempFile::new().unwrap();
    let enc =
        flate2::write::GzEncoder::new(tar_file.reopen().unwrap(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(enc);
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    header.set_mode(0o777);
    header.set_cksum();
    tar.append_link(&mut header, "terminator/link", "/etc/passwd")
        .unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    let dest = tempfile::tempdir().unwrap();
    assert!(extract(tar_file.path(), dest.path()).is_err());
}

#[test]
fn release_url_must_be_the_published_archive() {
    let version = "v9999.0.0";
    let asset = expected_asset(version);
    let good =
        format!("https://github.com/aiman2039/terminator/releases/download/{version}/{asset}");
    assert_eq!(validate_release_url(&good, version).unwrap(), asset);
    for bad in [
        format!("https://example.com/{asset}"),
        format!("https://github.com/other/repo/releases/download/{version}/{asset}"),
        format!("https://github.com/aiman2039/terminator/releases/download/v1/{asset}"),
        format!("https://github.com/aiman2039/terminator/releases/download/{version}/other.tar.gz"),
    ] {
        assert!(validate_release_url(&bad, version).is_err(), "{bad}");
    }
}

#[test]
fn checksum_parser_reads_release_sums_and_rejects_bad_values() {
    let asset = "terminator-v1.0.0-x86_64-unknown-linux-gnu.tar.gz";
    let sum = "a".repeat(64);
    let sums = format!(
        "{}  ./{}x\n{} *{asset}\nnothex  {asset}",
        "b".repeat(64),
        "other",
        sum
    );
    assert_eq!(expected_checksum(&sums, asset), Some(sum));
    assert_eq!(expected_checksum(&sums, "missing.tar.gz"), None);
    assert_eq!(expected_checksum("not-hex  x", "x"), None);
}

#[test]
fn install_status_reports_progress_and_errors() {
    assert_eq!(InstallStatus::Idle.text(), None);
    assert!(
        InstallStatus::Working("v2".into())
            .text()
            .unwrap()
            .contains("v2")
    );
    assert!(
        InstallStatus::Failed("offline".into())
            .text()
            .unwrap()
            .contains("offline")
    );
}
