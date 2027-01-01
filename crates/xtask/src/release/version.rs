use anyhow::{Context, Result, ensure};
use std::{collections::BTreeSet, fs, path::Path};
use toml_edit::{DocumentMut, Item};

pub(super) fn document(path: &Path) -> Result<DocumentMut> {
    fs::read_to_string(path)?
        .parse()
        .with_context(|| format!("Invalid TOML: {}", path.display()))
}

fn replace(item: &mut Item, version: &str) -> Result<()> {
    let decor = item
        .as_value()
        .context("Expected a version value")?
        .decor()
        .clone();
    let mut value = toml_edit::Value::from(version);
    *value.decor_mut() = decor;
    *item = Item::Value(value);
    Ok(())
}

pub(super) fn field<'a>(document: &'a DocumentMut, path: &[&str]) -> Result<&'a Item> {
    path.iter().try_fold(document.as_item(), |item, key| {
        item.get(key)
            .with_context(|| format!("Missing TOML field: {}", path.join(".")))
    })
}

fn field_mut<'a>(document: &'a mut DocumentMut, path: &[&str]) -> Result<&'a mut Item> {
    path.iter().try_fold(document.as_item_mut(), |item, key| {
        item.get_mut(key)
            .with_context(|| format!("Missing TOML field: {}", path.join(".")))
    })
}
/// The release version in the root workspace manifest.
pub fn current(root: &Path) -> Result<String> {
    let manifest = document(&root.join("Cargo.toml"))?;
    Ok(field(&manifest, &["workspace", "package", "version"])?
        .as_str()
        .context("Missing workspace version")?
        .to_owned())
}

pub(super) struct Prepared {
    pub(super) next: String,
    pub(super) manifest: String,
    pub(super) lock: String,
    pub(super) ios_project: String,
}

pub fn bump(root: &Path) -> Result<String> {
    let prepared = prepare(root)?;
    fs::write(root.join("Cargo.toml"), prepared.manifest)?;
    fs::write(root.join("Cargo.lock"), prepared.lock)?;
    fs::write(root.join("ios/project.yml"), prepared.ios_project)?;
    println!("Bumped workspace and iOS version to {}", prepared.next);
    Ok(prepared.next)
}

pub(super) fn prepare(root: &Path) -> Result<Prepared> {
    let mut manifest = document(&root.join("Cargo.toml"))?;
    let old = field(&manifest, &["workspace", "package", "version"])?
        .as_str()
        .context("Missing workspace version")?
        .to_owned();
    let parsed = semver::Version::parse(&old)?;
    ensure!(
        parsed.pre.is_empty() && parsed.build.is_empty(),
        "Expected a stable major.minor.patch workspace version"
    );
    let next = format!(
        "{}.{}.0",
        parsed.major,
        parsed
            .minor
            .checked_add(1)
            .context("Workspace minor version overflow")?
    );
    let names = inheriting_packages(root, &manifest)?;
    ensure!(
        !names.is_empty(),
        "No workspace packages inherit the version"
    );
    let mut lock = document(&root.join("Cargo.lock"))?;
    bump_lockfile(&mut lock, &names, (&old, &next))?;
    replace(
        field_mut(&mut manifest, &["workspace", "package", "version"])?,
        &next,
    )?;
    let ios_project = bump_ios_project(&root.join("ios/project.yml"), &next)?;
    Ok(Prepared {
        next,
        manifest: manifest.to_string(),
        lock: lock.to_string(),
        ios_project,
    })
}

/// Set the iOS marketing version in the XcodeGen spec.
fn bump_ios_project(path: &Path, next: &str) -> Result<String> {
    let source =
        fs::read_to_string(path).with_context(|| format!("Cannot read {}", path.display()))?;
    let needle = "MARKETING_VERSION:";
    let mut found: usize = 0;
    let mut output = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        let (body, ending) = if let Some(body) = line.strip_suffix("\r\n") {
            (body, "\r\n")
        } else if let Some(body) = line.strip_suffix('\n') {
            (body, "\n")
        } else {
            (line, "")
        };
        let Some((before, after)) = body.split_once(needle) else {
            output.push_str(line);
            continue;
        };
        found = found.saturating_add(1);
        let (spaces, quoted) = after.split_once('"').with_context(|| {
            format!("Expected a quoted MARKETING_VERSION in {}", path.display())
        })?;
        ensure!(
            spaces.chars().all(char::is_whitespace),
            "Expected a quoted MARKETING_VERSION in {}",
            path.display()
        );
        let (_, tail) = quoted
            .split_once('"')
            .with_context(|| format!("Unterminated MARKETING_VERSION in {}", path.display()))?;
        output.push_str(before);
        output.push_str(needle);
        output.push_str(spaces);
        output.push('"');
        output.push_str(next);
        output.push('"');
        output.push_str(tail);
        output.push_str(ending);
    }
    ensure!(
        found == 1,
        "Expected exactly one MARKETING_VERSION in {}; found {found}",
        path.display()
    );
    Ok(output)
}

/// Names of workspace member packages whose version is `version.workspace = true`.
pub(crate) fn inheriting_packages(root: &Path, manifest: &DocumentMut) -> Result<BTreeSet<String>> {
    let workspace = field(manifest, &["workspace"])?;
    let members = workspace
        .get("members")
        .context("Missing workspace members")?
        .as_array()
        .context("Missing workspace members")?;
    let excluded = workspace
        .get("exclude")
        .and_then(Item::as_array)
        .map(|values| {
            values
                .iter()
                .map(|v| {
                    glob::Pattern::new(v.as_str().context("Invalid workspace exclusion")?)
                        .map_err(Into::into)
                })
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    let mut names = BTreeSet::new();
    for member in members {
        let pattern = format!(
            "{}/{}",
            glob::Pattern::escape(&root.to_string_lossy()),
            member.as_str().context("Invalid workspace member")?
        );
        for directory in glob::glob(&pattern)? {
            let directory = directory?;
            let relative = directory.strip_prefix(root)?;
            if excluded
                .iter()
                .any(|pattern| pattern.matches_path(relative))
            {
                continue;
            }
            if let Some(name) = inheriting_package(&directory)? {
                names.insert(name);
            }
        }
    }
    Ok(names)
}

fn inheriting_package(directory: &Path) -> Result<Option<String>> {
    let member = document(&directory.join("Cargo.toml"))?;
    let package = field(&member, &["package"])?;
    if package
        .get("version")
        .and_then(|v| v.get("workspace"))
        .and_then(Item::as_bool)
        == Some(true)
    {
        return Ok(Some(
            package
                .get("name")
                .context("Missing package name")?
                .as_str()
                .context("Missing package name")?
                .to_owned(),
        ));
    }
    Ok(None)
}

/// Move every local workspace entry in Cargo.lock from `old` to `next`.
fn bump_lockfile(
    lock: &mut DocumentMut,
    names: &BTreeSet<String>,
    (old, next): (&str, &str),
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for package in field_mut(lock, &["package"])?
        .as_array_of_tables_mut()
        .context("Missing lockfile packages")?
        .iter_mut()
    {
        let name = package
            .get("name")
            .context("Missing lockfile package name")?
            .as_str()
            .context("Missing lockfile package name")?
            .to_owned();
        if !names.contains(&name) || package.contains_key("source") {
            continue;
        }
        ensure!(
            package.get("version").and_then(Item::as_str) == Some(old) && seen.insert(name.clone()),
            "Unexpected lockfile entry for {name}; no files changed"
        );
        replace(
            package
                .get_mut("version")
                .context("Missing lockfile version")?,
            next,
        )?;
    }
    ensure!(
        seen == *names,
        "Workspace packages missing from Cargo.lock; no files changed"
    );
    Ok(())
}
