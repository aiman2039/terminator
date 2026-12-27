use super::*;

fn sums(version: &str) -> String {
    assets(version)
        .iter()
        .enumerate()
        .map(|(index, (_, asset, _))| format!("{}  {asset}", index.to_string().repeat(64)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn filled(source: &str, version: &str) -> String {
    let values = values(
        version,
        &checksums(&sums(version)),
        "https://example.test/terminator",
    )
    .unwrap()
    .0;
    let template = root().join("packaging").join(source);
    fill(&std::fs::read_to_string(template).unwrap(), &values).unwrap()
}

#[test]
fn manifests_fill_every_placeholder_from_the_release_checksums() {
    let values = values(
        "1.2.3",
        &checksums(&sums("1.2.3")),
        "https://example.test/terminator/",
    )
    .unwrap()
    .0;
    for template in templates("1.2.3") {
        let source = root().join("packaging").join(template.source);
        let text = fill(&std::fs::read_to_string(source).unwrap(), &values).unwrap();
        assert!(!text.trim().is_empty(), "{}", template.target);
    }
    let cask = filled("homebrew/terminator-workspace.rb.in", "1.2.3");
    assert!(cask.contains(&format!("sha256 \"{}\"", "0".repeat(64))));
    assert!(cask.contains(
        "https://github.com/aiman2039/terminator/releases/download/v1.2.3/terminator-v1.2.3-macos.dmg"
    ));
    let pkgbuild = filled("aur/PKGBUILD.in", "1.2.3");
    assert!(pkgbuild.contains(&format!("sha256sums_aarch64=('{}')", "2".repeat(64))));
    assert!(pkgbuild.contains("pkgname=terminator-workspace-bin"));
    let formula = filled("homebrew/terminator-workspace-linux.rb.in", "1.2.3");
    assert!(formula.contains("terminator-v1.2.3-x86_64-unknown-linux-gnu-portable.tar.gz"));
    assert!(formula.contains(&"5".repeat(64)));
    let install_list = filled("apt/terminator-workspace.list.in", "1.2.3");
    assert!(install_list.contains("https://example.test/terminator/apt stable main"));
    let srcinfo = filled("aur/.SRCINFO.in", "1.2.3");
    assert!(srcinfo.contains("\tpkgver = 1.2.3\n"));
    assert!(srcinfo.contains("\tsource_x86_64 = https://github.com/aiman2039/terminator/"));
    let installer = filled("winget/aiman2039.Terminator.installer.yaml.in", "1.2.3");
    assert!(installer.contains(&format!("InstallerSha256: {}", "3".repeat(64))));
    assert!(installer.contains("terminator-v1.2.3-x86_64-pc-windows-msvc-setup.exe"));
    assert!(installer.contains("Custom: /DEPENDENCIES=none"));
    let scoop = filled("scoop/terminator-workspace.json.in", "1.2.3");
    assert!(scoop.contains("terminator-v1.2.3-x86_64-pc-windows-msvc.zip"));
    assert!(scoop.contains(&"4".repeat(64)));
    let script = filled("chocolatey/tools/chocolateyinstall.ps1.in", "1.2.3");
    assert!(script.contains(&"4".repeat(64)));
    assert!(script.contains("Install-ChocolateyZipPackage"));
    let list = filled("apt/terminator-workspace.list.in", "1.2.3");
    assert!(list.contains("https://example.test/terminator/apt stable main"));
    let repo = filled("rpm/terminator-workspace.repo.in", "1.2.3");
    assert!(repo.contains("baseurl=https://example.test/terminator/rpm/stable"));
    let snap = filled("snap/snapcraft.yaml.in", "1.2.3");
    assert!(snap.contains("version: '1.2.3'"));
    assert!(snap.contains("confinement: classic"));
}

#[test]
fn checksums_accept_the_release_workflow_prefix() {
    let sum = "a".repeat(64);
    let parsed = checksums(&format!("{sum}  ./x.dmg\n{sum} *y.zip"));
    assert_eq!(parsed.get("x.dmg"), Some(&sum));
    assert_eq!(parsed.get("y.zip"), Some(&sum));
}

#[test]
fn manifests_refuse_a_missing_checksum_or_placeholder() {
    let partial = sums("1.2.3").lines().take(2).collect::<Vec<_>>().join("\n");
    assert!(
        values(
            "1.2.3",
            &checksums(&partial),
            "https://example.test/terminator"
        )
        .is_err()
    );
    assert!(
        values(
            "latest",
            &checksums(&sums("latest")),
            "https://example.test/terminator"
        )
        .is_err()
    );
    assert!(
        values(
            "1.2.3-beta.1",
            &checksums(&sums("1.2.3-beta.1")),
            "https://example.test/terminator"
        )
        .is_err()
    );
    assert!(
        fill(
            "version @VERSION@ @OTHER@",
            &[("VERSION".into(), "1".into())]
        )
        .is_err()
    );
    assert_eq!(
        fill("a@b.c @VERSION@", &[("VERSION".into(), "1".into())]).unwrap(),
        "a@b.c 1"
    );
}

#[cfg(unix)]
fn all_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap())
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                files.insert(relative, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    files
}

#[cfg(unix)]
#[test]
fn python_manifest_helper_matches_rust_output() {
    if std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let sums_file = dir.path().join("SHA256SUMS.txt");
    std::fs::write(&sums_file, sums("1.2.3")).unwrap();
    let rust_out = dir.path().join("rust");
    let python_out = dir.path().join("python");
    run(
        "1.2.3",
        &sums_file,
        Some(rust_out.clone()),
        Some("https://example.test/terminator".into()),
    )
    .unwrap();
    let status = std::process::Command::new("python3")
        .arg(root().join("scripts/package-manifests.py"))
        .args(["--version", "1.2.3"])
        .arg("--sums")
        .arg(&sums_file)
        .arg("--output")
        .arg(&python_out)
        .args(["--repo-url", "https://example.test/terminator"])
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(all_files(&rust_out), all_files(&python_out));
}

#[test]
fn windows_manifests_are_skipped_when_windows_assets_are_absent() {
    let text = assets("1.2.3")
        .into_iter()
        .filter(|(_, _, windows)| !windows)
        .enumerate()
        .map(|(index, (_, asset, _))| format!("{}  {asset}", index.to_string().repeat(64)))
        .collect::<Vec<_>>()
        .join("\n");
    let (_, windows) = values(
        "1.2.3",
        &checksums(&text),
        "https://example.test/terminator",
    )
    .unwrap();
    assert!(!windows);
    let output = tempfile::tempdir().unwrap();
    let sums_file = output.path().join("SHA256SUMS.txt");
    std::fs::write(&sums_file, text).unwrap();
    run("1.2.3", &sums_file, Some(output.path().join("out")), None).unwrap();
    let out = output.path().join("out");
    assert!(out.join("terminator-workspace.rb").is_file());
    assert!(out.join("PKGBUILD").is_file());
    assert!(out.join(".SRCINFO").is_file());
    assert!(out.join("apt/terminator-workspace.list").is_file());
    assert!(!out.join("scoop/terminator-workspace.json").exists());
    assert!(!out.join("winget").exists());
}
