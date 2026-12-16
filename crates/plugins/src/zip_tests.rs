use super::*;
use std::io::Write;
use zip::write::SimpleFileOptions;

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
}

/// A zip with `entries` (name, text) and the plugin from `tests`.
fn zip_with(dir: &Path, entries: &[(&str, &[u8])], with_plugin: bool) -> PathBuf {
    let path = dir.join("plugin.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    if with_plugin {
        let source = dir.join("source");
        let plugin = crate::tests::write_plugin(&source);
        for rel in [
            PLUGIN_FILE,
            "themes/nord.toml",
            "themes/ghostty.conf",
            "tasks.toml",
            "flows/review.toml",
            "layouts/dev.toml",
        ] {
            writer
                .start_file(format!("nord-pack/{rel}"), options())
                .unwrap();
            writer
                .write_all(&std::fs::read(plugin.join(rel)).unwrap())
                .unwrap();
        }
    }
    for (name, data) in entries {
        writer.start_file(*name, options()).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
    path
}

#[test]
fn a_zip_of_the_plugin_folder_installs() {
    let root = tempfile::tempdir().unwrap();
    let zip = zip_with(root.path(), &[], true);
    let plugins = root.path().join("plugins");
    let plugin = install(&zip, &plugins).unwrap();
    assert_eq!(plugin.folder, "nord-pack");
    assert!(plugin.loaded.is_ok());
}

#[test]
fn zip_path_traversal_and_absolute_paths_are_refused() {
    for name in [
        "../evil.toml",
        "nord-pack/../../evil.toml",
        "/etc/evil",
        "\\evil",
        "C:/evil",
    ] {
        let root = tempfile::tempdir().unwrap();
        let zip = zip_with(root.path(), &[(name, b"x")], true);
        let plugins = root.path().join("plugins");
        let error = install(&zip, &plugins).unwrap_err();
        assert!(
            matches!(error, InstallError::Unsafe(_) | InstallError::Zip(_)),
            "{name}: {error}"
        );
        assert!(!root.path().join("evil.toml").exists());
        assert_eq!(std::fs::read_dir(&plugins).unwrap().count(), 0, "{name}");
    }
}

#[test]
fn zip_symlinks_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("link.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    writer
        .add_symlink("nord-pack/tasks.toml", "/etc/passwd", options())
        .unwrap();
    writer.finish().unwrap();
    let error = install(&path, &root.path().join("plugins")).unwrap_err();
    assert!(matches!(error, InstallError::Link(_)), "{error}");
}

#[test]
fn zip_size_limits_are_enforced() {
    let root = tempfile::tempdir().unwrap();
    let big = vec![b'a'; usize::try_from(MAX_FILE_BYTES).unwrap() + 1];
    let zip = zip_with(root.path(), &[("nord-pack/big.bin", &big)], true);
    let error = install(&zip, &root.path().join("plugins")).unwrap_err();
    assert!(matches!(error, InstallError::TooLarge), "{error}");

    let root = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("f{i}")).collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    let zip = zip_with(root.path(), &entries, false);
    let error = install(&zip, &root.path().join("plugins")).unwrap_err();
    assert!(matches!(error, InstallError::TooLarge), "{error}");
}

#[cfg(unix)]
#[test]
fn folder_install_refuses_links() {
    let root = tempfile::tempdir().unwrap();
    let source = crate::tests::write_plugin(root.path());
    std::os::unix::fs::symlink("/etc/passwd", source.join("passwd")).unwrap();
    let error = install(&source, &root.path().join("plugins")).unwrap_err();
    assert!(matches!(error, InstallError::Link(_)), "{error}");
}
