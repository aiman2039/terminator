//! Guards for files that must agree with each other: the release version
//! (`Cargo.toml`, `Cargo.lock`, `ios/project.yml`) and the RUSTSEC ignore
//! lists of every scanner. Ordinary tests, so `cargo test` and
//! `cargo nextest` enforce them on every platform.
use crate::harness::root;
use crate::release::version;
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;

fn document(path: &Path) -> Result<DocumentMut> {
    fs::read_to_string(path)
        .with_context(|| format!("Cannot read {}", path.display()))?
        .parse()
        .with_context(|| format!("Invalid TOML: {}", path.display()))
}

fn describe(left_only: &BTreeSet<String>, right_only: &BTreeSet<String>) -> String {
    format!(
        "only in the first: [{}]; only in the second: [{}]",
        left_only.iter().cloned().collect::<Vec<_>>().join(", "),
        right_only.iter().cloned().collect::<Vec<_>>().join(", ")
    )
}

fn diff(left: &BTreeSet<String>, right: &BTreeSet<String>) -> (BTreeSet<String>, BTreeSet<String>) {
    (
        left.difference(right).cloned().collect(),
        right.difference(left).cloned().collect(),
    )
}

#[test]
fn workspace_version_is_the_same_in_lockfile_and_ios_project() -> Result<()> {
    let root = root();
    let current = version::current(&root)?;
    let manifest = document(&root.join("Cargo.toml"))?;
    let members = version::inheriting_packages(&root, &manifest)?;
    ensure!(
        !members.is_empty(),
        "No workspace package inherits the workspace version"
    );
    let lock = document(&root.join("Cargo.lock"))?;
    let packages = lock
        .get("package")
        .and_then(toml_edit::Item::as_array_of_tables)
        .context("Missing Cargo.lock packages")?;
    let mut seen = BTreeSet::new();
    for package in packages {
        if package.contains_key("source") {
            continue;
        }
        let name = package
            .get("name")
            .and_then(toml_edit::Item::as_str)
            .context("Cargo.lock package without a name")?;
        if !members.contains(name) {
            continue;
        }
        ensure!(
            seen.insert(name.to_owned()),
            "Cargo.lock lists {name} twice"
        );
        let locked = package.get("version").and_then(toml_edit::Item::as_str);
        ensure!(
            locked == Some(current.as_str()),
            "Cargo.lock has {name} at {locked:?} but Cargo.toml says {current}; bump every version file together"
        );
    }
    let missing: BTreeSet<String> = members.difference(&seen).cloned().collect();
    ensure!(
        missing.is_empty(),
        "Cargo.lock is missing workspace packages: {missing:?}"
    );
    let project = fs::read_to_string(root.join("ios/project.yml"))?;
    let marketing: Vec<&str> = project
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("MARKETING_VERSION:")?;
            Some(rest.trim().trim_matches('"'))
        })
        .collect();
    ensure!(
        marketing == [current.as_str()],
        "ios/project.yml MARKETING_VERSION is {marketing:?} but Cargo.toml says {current}"
    );
    Ok(())
}

/// Every pin of the toolchain (workflow, Dockerfile, `rust-toolchain.toml`)
/// matches `[workspace.package].rust-version`.
#[test]
fn rust_toolchain_pins_agree() -> Result<()> {
    let root = root();
    let manifest = document(&root.join("Cargo.toml"))?;
    let version = manifest
        .get("workspace")
        .and_then(toml_edit::Item::as_table)
        .and_then(|workspace| workspace.get("package"))
        .and_then(toml_edit::Item::as_table)
        .and_then(|package| package.get("rust-version"))
        .and_then(toml_edit::Item::as_str)
        .context("Missing workspace.package.rust-version")?
        .to_owned();
    let mut pins = Vec::new();
    let toolchain = fs::read_to_string(root.join("rust-toolchain.toml"))?;
    pins.extend(pinned(&toolchain, "channel", "rust-toolchain.toml"));
    let mut files = Vec::new();
    for directory in [".github/workflows", ".github/actions"] {
        for entry in fs::read_dir(root.join(directory))? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|kind| kind == "yaml" || kind == "yml")
            {
                files.push(path);
            } else if path.is_dir() && path.join("action.yml").is_file() {
                files.push(path.join("action.yml"));
            }
        }
    }
    for entry in fs::read_dir(root.join("scripts"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|kind| kind == "Dockerfile") {
            files.push(path);
        }
    }
    for path in files {
        let name = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let source = fs::read_to_string(&path)?;
        pins.extend(pinned(&source, "toolchain:", &name));
        pins.extend(pinned(&source, "RUST_VERSION:", &name));
        pins.extend(pinned(&source, "RUST_VERSION=", &name));
    }
    ensure!(
        pins.len() >= 10,
        "Expected the toolchain to be pinned in the workflows and Dockerfiles, found {pins:?}"
    );
    let wrong: Vec<&(PathBuf, String)> =
        pins.iter().filter(|(_, value)| value != &version).collect();
    ensure!(
        wrong.is_empty(),
        "Toolchain pins disagree with Cargo.toml rust-version {version}: {wrong:?}"
    );
    Ok(())
}

/// Version-looking values that follow `prefix` in `source`.
fn pinned(source: &str, prefix: &str, file: &str) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for line in source.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let Some((_, rest)) = line.split_once(prefix) else {
            continue;
        };
        let value = rest
            .trim_start_matches(|c: char| c == '=' || c == '"' || c == '\'' || c.is_whitespace());
        let end = value
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(value.len());
        let Some(value) = value.get(..end) else {
            continue;
        };
        if value.matches('.').count() == 2 {
            out.push((PathBuf::from(file), value.to_owned()));
        }
    }
    out
}

#[test]
fn advisory_ignores_agree_in_every_scanner_config() -> Result<()> {
    let root = root();
    let audit_doc = document(&root.join(".cargo/audit.toml"))?;
    let audit = id_set(
        table_field(&audit_doc, "advisories", "ignore")?,
        "cargo audit ignores",
    )?;
    let deny_doc = document(&root.join("deny.toml"))?;
    let deny = id_set(
        table_field(&deny_doc, "advisories", "ignore")?,
        "cargo deny ignores",
    )?;
    let osv_doc = document(&root.join("osv-scanner.toml"))?;
    let osv_item = osv_doc
        .as_item()
        .get("IgnoredVulns")
        .context("Missing osv-scanner ignores")?;
    let osv = id_set(osv_item, "osv-scanner ignores")?;
    for (name, other) in [("deny.toml", &deny), ("osv-scanner.toml", &osv)] {
        let (only_audit, only_other) = diff(&audit, other);
        ensure!(
            only_audit.is_empty() && only_other.is_empty(),
            ".cargo/audit.toml and {name} ignore different advisories: {}",
            describe(&only_audit, &only_other)
        );
    }
    Ok(())
}

fn table_field<'a>(
    document: &'a DocumentMut,
    table: &str,
    field: &str,
) -> Result<&'a toml_edit::Item> {
    document
        .get(table)
        .and_then(toml_edit::Item::as_table)
        .and_then(|table| table.get(field))
        .with_context(|| format!("Missing {table}.{field}"))
}

/// RUSTSEC ids in an array of strings or of `{ id = "..." }` tables.
fn id_set(item: &toml_edit::Item, label: &str) -> Result<BTreeSet<String>> {
    let mut ids = Vec::new();
    if let Some(values) = item.as_array() {
        for value in values {
            let id = value
                .as_str()
                .or_else(|| {
                    value
                        .as_inline_table()
                        .and_then(|table| table.get("id"))
                        .and_then(toml_edit::Value::as_str)
                })
                .with_context(|| format!("Unnamed entry in {label}: {value}"))?;
            ids.push(id.to_owned());
        }
    } else if let Some(tables) = item.as_array_of_tables() {
        for table in tables {
            let id = table
                .get("id")
                .and_then(toml_edit::Item::as_str)
                .with_context(|| format!("Unnamed entry in {label}"))?;
            ids.push(id.to_owned());
        }
    } else {
        bail!("Missing {label}");
    }
    let unique: BTreeSet<String> = ids.iter().cloned().collect();
    ensure!(
        unique.len() == ids.len(),
        "{label} list an advisory twice: {ids:?}"
    );
    Ok(unique)
}
