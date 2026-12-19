//! Policy file trust checks and the short-refresh parsed policy cache.
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::{ENV_POLICY_FILE, EffectivePolicy, Policy, PolicyError, REFRESH_EVERY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trust {
    Strict,
    #[cfg(test)]
    Unchecked,
}

pub(super) fn load_from_path(path: &Path, explicit: bool, trust: Trust) -> EffectivePolicy {
    match read_checked(path, trust) {
        Ok(Some(policy)) => EffectivePolicy {
            policy,
            source: Some(path.to_path_buf()),
            error: None,
        },
        Ok(None) if !explicit => EffectivePolicy::default(),
        Ok(None) => fail_closed(path, PolicyError::Missing.to_string()),
        Err(error) => fail_closed(path, error.to_string()),
    }
}

fn fail_closed(path: &Path, error: String) -> EffectivePolicy {
    EffectivePolicy {
        policy: Policy::restrictive(),
        source: Some(path.to_path_buf()),
        error: Some(error),
    }
}

pub(super) fn read_checked(path: &Path, trust: Trust) -> Result<Option<Policy>, PolicyError> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(PolicyError::Read),
    };
    if meta.file_type().is_symlink() {
        return Err(if std::fs::metadata(path).is_err() {
            PolicyError::BrokenSymlink
        } else {
            PolicyError::Symlink
        });
    }
    if !meta.file_type().is_file() {
        return Err(PolicyError::NotRegular);
    }
    #[cfg(unix)]
    if matches!(trust, Trust::Strict) {
        use std::os::unix::fs::MetadataExt;
        check_file_attrs(FileAttrs {
            uid: meta.uid(),
            mode: meta.mode(),
        })?;
    }
    let _ = trust;
    let bytes = std::fs::read(path).map_err(|_| PolicyError::Read)?;
    let text = String::from_utf8(bytes).map_err(|_| PolicyError::Utf8)?;
    Policy::parse(&text).map(Some)
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
pub(super) struct FileAttrs {
    pub(super) uid: u32,
    pub(super) mode: u32,
}

#[cfg(unix)]
pub(super) fn check_file_attrs(attrs: FileAttrs) -> Result<(), PolicyError> {
    if attrs.uid != 0 {
        return Err(PolicyError::Owner);
    }
    if attrs.mode & 0o022 != 0 {
        return Err(PolicyError::Writable);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    uid: u32,
    #[cfg(unix)]
    mode: u32,
}

impl FileStamp {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            dev: meta.dev(),
            #[cfg(unix)]
            ino: meta.ino(),
            #[cfg(unix)]
            uid: meta.uid(),
            #[cfg(unix)]
            mode: meta.mode(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PathStamp {
    Missing,
    Present(FileStamp),
    Unreadable,
}

fn path_stamp(path: &Path) -> PathStamp {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => PathStamp::Present(FileStamp::of(&meta)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => PathStamp::Missing,
        Err(_) => PathStamp::Unreadable,
    }
}

struct CacheEntry {
    path: PathBuf,
    explicit: bool,
    stamp: PathStamp,
    effective: EffectivePolicy,
}

pub(super) struct PolicyCache {
    entry: Option<CacheEntry>,
    checked: Option<Instant>,
    refresh_every: Duration,
}

impl Default for PolicyCache {
    fn default() -> Self {
        Self {
            entry: None,
            checked: None,
            refresh_every: REFRESH_EVERY,
        }
    }
}

pub(super) struct SourceSpec {
    pub(super) path: PathBuf,
    pub(super) explicit: bool,
    pub(super) trust: Trust,
}

impl PolicyCache {
    pub(super) fn poll(
        &mut self,
        source: SourceSpec,
        now: Instant,
        force: bool,
    ) -> EffectivePolicy {
        let SourceSpec {
            path,
            explicit,
            trust,
        } = source;
        if !force
            && let Some(entry) = &self.entry
            && entry.path == path
            && entry.explicit == explicit
            && self
                .checked
                .is_some_and(|at| now.saturating_duration_since(at) < self.refresh_every)
        {
            return entry.effective.clone();
        }
        let stamp = path_stamp(&path);
        if let Some(entry) = &self.entry
            && entry.path == path
            && entry.explicit == explicit
            && entry.stamp == stamp
        {
            self.checked = Some(now);
            return entry.effective.clone();
        }
        let effective = load_from_path(&path, explicit, trust);
        self.entry = Some(CacheEntry {
            path,
            explicit,
            stamp,
            effective: effective.clone(),
        });
        self.checked = Some(now);
        effective
    }

    pub(super) fn cached(&self) -> EffectivePolicy {
        self.entry
            .as_ref()
            .map(|entry| entry.effective.clone())
            .unwrap_or_default()
    }
}

static POLICY_CACHE: OnceLock<Mutex<PolicyCache>> = OnceLock::new();

pub(super) fn with_cache<R>(apply: impl FnOnce(&mut PolicyCache) -> R) -> R {
    let mutex = POLICY_CACHE.get_or_init(|| Mutex::new(PolicyCache::default()));
    let mut guard = mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    apply(&mut guard)
}

fn policy_source() -> (PathBuf, bool) {
    if let Some(explicit) = std::env::var_os(ENV_POLICY_FILE) {
        return (PathBuf::from(explicit), true);
    }
    (platform_policy_path(), false)
}

pub(super) fn global_poll(force: bool) -> EffectivePolicy {
    let (path, explicit) = policy_source();
    let now = Instant::now();
    with_cache(|cache| {
        cache.poll(
            SourceSpec {
                path,
                explicit,
                trust: Trust::Strict,
            },
            now,
            force,
        )
    })
}

/// The platform path of the managed policy file.
#[must_use]
pub fn platform_policy_path() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/Terminator/policy.toml")
    } else if cfg!(target_os = "windows") {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("Terminator")
            .join("policy.toml")
    } else {
        PathBuf::from("/etc/terminator/policy.toml")
    }
}
