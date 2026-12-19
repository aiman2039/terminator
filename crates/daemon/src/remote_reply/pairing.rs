//! Pairing codes, device tokens and failure limits of the phone page.
//!
//! A code is valid once for [`CODE_TTL_SECS`]. A device token has 256
//! random bits; the device file keeps only its SHA-256, mode 0600. Codes
//! and tokens are [`Secret`]s: never in argv, URLs, logs or debug output.
use anyhow::Result;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::SystemTime,
};
use subtle::ConstantTimeEq;
use terminator_core::remote_reply::{CODE_TTL_SECS, Device, Secret};

/// Crockford base32: no I, L, O or U to misread.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LEN: usize = 8;
const DEVICE_FILE: &str = "remote-reply-devices.json";
const DEVICE_LOCK: &str = "remote-reply-devices.lock";
const MAX_DEVICES: usize = 16;

/// Too many failures inside `window` seconds lock the check for `lockout`.
#[derive(Debug)]
pub(super) struct Limiter {
    max: usize,
    window: u64,
    lockout: u64,
    failures: VecDeque<u64>,
    locked_until: u64,
}

impl Limiter {
    pub(super) fn new(max: usize, window: u64, lockout: u64) -> Self {
        Self {
            max,
            window,
            lockout,
            failures: VecDeque::new(),
            locked_until: 0,
        }
    }

    pub(super) fn locked(&self, now: u64) -> bool {
        now < self.locked_until
    }

    /// Counts one failure; `true` when it starts a lockout.
    pub(super) fn fail(&mut self, now: u64) -> bool {
        while self
            .failures
            .front()
            .is_some_and(|t| now.saturating_sub(*t) >= self.window)
        {
            self.failures.pop_front();
        }
        self.failures.push_back(now);
        if self.failures.len() < self.max {
            return false;
        }
        self.failures.clear();
        self.locked_until = now.saturating_add(self.lockout);
        true
    }
}

/// Why a pairing or a token was refused.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// Wrong, used or expired code, or an unknown token.
    Invalid,
    /// Too many failures; wait for the lockout to end.
    Locked,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredDevice {
    id: String,
    name: String,
    created: u64,
    /// Hex SHA-256 of the token.
    hash: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn stamp_of(file: &Path) -> Stamp {
    match std::fs::metadata(file) {
        Ok(meta) => Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
        },
        Err(_) => Stamp {
            modified: None,
            len: 0,
        },
    }
}

/// Pairing state of one daemon. Devices live in the shared data directory.
pub(super) struct Pairing {
    file: PathBuf,
    lock_file: PathBuf,
    code: Option<(Secret, u64)>,
    devices: Option<Vec<StoredDevice>>,
    stamp: Option<Stamp>,
    last_seen: HashMap<String, u64>,
    pair_limit: Limiter,
    token_limit: Limiter,
}

struct FileLock(std::fs::File);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

impl Pairing {
    pub(super) fn new(data: &Path) -> Self {
        Self {
            file: data.join(DEVICE_FILE),
            lock_file: data.join(DEVICE_LOCK),
            code: None,
            devices: None,
            stamp: None,
            last_seen: HashMap::new(),
            // 5 wrong codes in 5 minutes burn the code and lock pairing.
            pair_limit: Limiter::new(5, 300, 300),
            // 20 unknown tokens in a minute lock the API for a minute.
            token_limit: Limiter::new(20, 60, 60),
        }
    }

    /// Takes the cross-process lock of the shared device file.
    fn lock(&self) -> Result<FileLock> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.lock_file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.lock_file, std::fs::Permissions::from_mode(0o600))?;
        }
        file.lock_exclusive()?;
        Ok(FileLock(file))
    }

    /// A new one-time code; it replaces an unused earlier one.
    pub(super) fn new_code(&mut self, now: u64) -> Result<(Secret, u64)> {
        let mut bytes = [0u8; CODE_LEN];
        random(&mut bytes)?;
        let code: String = bytes
            .iter()
            .map(|b| char::from(*CODE_ALPHABET.get(usize::from(b & 31)).unwrap_or(&b'0')))
            .collect();
        let expires = now.saturating_add(CODE_TTL_SECS);
        self.code = Some((Secret::new(code.clone()), expires));
        Ok((Secret::new(code), expires))
    }

    /// Exchanges a code for a new device token. The code is used up on
    /// success; enough failures burn it and lock pairing.
    pub(super) fn pair(&mut self, code: &str, name: &str, now: u64) -> Result<Secret, Refused> {
        if self.pair_limit.locked(now) {
            return Err(Refused::Locked);
        }
        let typed: String = code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let valid = self.code.as_ref().is_some_and(|(code, expires)| {
            now < *expires && bool::from(code.expose().as_bytes().ct_eq(typed.as_bytes()))
        });
        if !valid {
            if self.pair_limit.fail(now) {
                self.code = None;
            }
            return Err(Refused::Invalid);
        }
        self.code = None;
        self.add_device(name, now).map_err(|_| Refused::Invalid)
    }

    fn add_device(&mut self, name: &str, now: u64) -> Result<Secret> {
        let mut bytes = [0u8; 32];
        random(&mut bytes)?;
        let token = Secret::new(hex::encode(bytes));
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        let name = match name.trim() {
            "" => "Phone".to_owned(),
            name => name.to_owned(),
        };
        let _lock = self.lock()?;
        let mut devices = self.load_locked();
        devices.push(StoredDevice {
            id: terminator_core::id(),
            name,
            created: now,
            hash: digest(token.expose()),
        });
        // The oldest pairing goes first when the list is full.
        let extra = devices.len().saturating_sub(MAX_DEVICES);
        devices.drain(..extra);
        self.save_locked(devices)?;
        Ok(token)
    }

    /// The device a bearer token belongs to. Every stored hash is compared
    /// in constant time, so the time does not tell which one matched.
    pub(super) fn authenticate(&mut self, token: &str, now: u64) -> Result<String, Refused> {
        if self.token_limit.locked(now) {
            return Err(Refused::Locked);
        }
        let Ok(_lock) = self.lock() else {
            return Err(Refused::Invalid);
        };
        let hash = digest(token);
        let mut found = None;
        for device in self.load_locked() {
            if bool::from(device.hash.as_bytes().ct_eq(hash.as_bytes())) {
                found = Some(device.id);
            }
        }
        let Some(id) = found else {
            self.token_limit.fail(now);
            return Err(Refused::Invalid);
        };
        self.last_seen.insert(id.clone(), now);
        Ok(id)
    }

    pub(super) fn revoke(&mut self, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut devices = self.load_locked();
        devices.retain(|d| d.id != id);
        self.last_seen.remove(id);
        self.save_locked(devices)
    }

    pub(super) fn devices(&mut self) -> Vec<Device> {
        let Ok(_lock) = self.lock() else {
            return Vec::new();
        };
        self.load_locked()
            .into_iter()
            .map(|d| Device {
                last_seen: self.last_seen.get(&d.id).copied(),
                id: d.id,
                name: d.name,
                created: d.created,
            })
            .collect()
    }

    /// The saved devices, reloaded when another generation changed the
    /// file. The caller holds the file lock. A missing or unreadable file
    /// means no devices: a damaged file never grants access.
    fn load_locked(&mut self) -> Vec<StoredDevice> {
        let stamp = stamp_of(&self.file);
        if self.devices.is_none() || self.stamp != Some(stamp) {
            let devices = std::fs::read(&self.file)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            self.devices = Some(devices);
            self.stamp = Some(stamp_of(&self.file));
        }
        self.devices.clone().unwrap_or_default()
    }

    fn save_locked(&mut self, devices: Vec<StoredDevice>) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&devices)?;
        terminator_core::atomic_write(&self.file, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.file, std::fs::Permissions::from_mode(0o600))?;
        }
        self.devices = Some(devices);
        self.stamp = Some(stamp_of(&self.file));
        Ok(())
    }
}

/// Fills `bytes` from the OS random source.
fn random(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|_| anyhow::anyhow!("No system randomness"))
}

fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}
