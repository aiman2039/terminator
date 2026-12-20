//! The daemon relay identity and the paired devices, both 0600 files in the
//! shared data directory. Push keys and APNs tokens never leave these files
//! except inside the encrypted session or a signed push frame.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use terminator_core::now;
use terminator_core::remote_relay::{Device, Scope};
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::control::{DeviceEntry, DeviceList, clean_device_name};
use terminator_relay_proto::keys::{self, b64};
use zeroize::Zeroizing;

const IDENTITY_FILE: &str = "relay-identity.key";
const DEVICES_FILE: &str = "relay-devices.json";
/// Serializes device-file writes across daemon generations.
const DEVICES_LOCK: &str = "relay-devices.lock";
/// The relay refuses longer lists.
const MAX_DEVICES: usize = 32;

/// The daemon identity key and its room.
pub(crate) struct Identity {
    pub(crate) signer: LocalSigner,
    pub(crate) public_key: Vec<u8>,
    pub(crate) room_id: String,
}

impl Identity {
    /// Reads `$data/relay-identity.key`, or makes a new key there (0600).
    pub(super) fn load_or_create(data: &Path) -> Result<Self> {
        let file = data.join(IDENTITY_FILE);
        let signer = if let Some(bytes) = terminator_core::secret_file::read_secret(&file)
            .context("Cannot read the relay identity key")?
        {
            let bytes = Zeroizing::new(bytes);
            LocalSigner::from_secret_bytes(&bytes)
                .map_err(|_| anyhow::anyhow!("The relay identity key file is damaged"))?
        } else {
            let signer = LocalSigner::generate();
            let secret = signer.secret_bytes();
            match terminator_core::secret_file::create_secret(&file, &secret[..]) {
                Ok(()) => signer,
                Err(error) if error.is_already_exists() => {
                    let bytes = terminator_core::secret_file::read_secret(&file)
                        .context("Cannot read the relay identity key")?
                        .ok_or_else(|| anyhow::anyhow!("The relay identity key disappeared"))?;
                    let bytes = Zeroizing::new(bytes);
                    LocalSigner::from_secret_bytes(&bytes)
                        .map_err(|_| anyhow::anyhow!("The relay identity key file is damaged"))?
                }
                Err(error) => {
                    return Err(error).context("Cannot create the relay identity key");
                }
            }
        };
        let public_key = signer.public_key_bytes();
        let room_id = keys::room_id(&public_key)?;
        Ok(Self {
            signer,
            public_key,
            room_id,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredDevice {
    pub id: String,
    /// base64url compressed P-256 key.
    #[serde(rename = "pub")]
    pub public_key: String,
    pub name: String,
    pub created: u64,
    /// base64url 32-byte push key.
    pub push_key: String,
    #[serde(default)]
    pub apns_token: Option<String>,
    /// Last push `seq` used; the next push uses one more.
    #[serde(default)]
    pub push_seq: u64,
    /// What the device may do (`remote-terminal-v1`); Notices by default.
    #[serde(default)]
    pub scope: Scope,
    /// Unix seconds when Full control drops to View (managed policy expiry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_expires: Option<u64>,
}

impl std::fmt::Debug for StoredDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredDevice")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("created", &self.created)
            .field("push_key", &"<redacted>")
            .field(
                "apns_token",
                &self.apns_token.as_ref().map(|_| "<redacted>"),
            )
            .field("push_seq", &self.push_seq)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Devices {
    #[serde(default)]
    version: u64,
    #[serde(default)]
    pairing_version: u64,
    #[serde(default)]
    devices: Vec<StoredDevice>,
}

fn sanitize_devices(data: &mut Devices) -> bool {
    let mut changed = false;
    for device in &mut data.devices {
        let clean = clean_device_name(&device.name);
        if clean != device.name {
            device.name = clean;
            changed = true;
        }
    }
    changed
}

fn find_mut<'a>(data: &'a mut Devices, id: &str) -> Result<&'a mut StoredDevice> {
    data.devices
        .iter_mut()
        .find(|d| d.id == id)
        .context("Unknown device")
}

/// Clamps Full control expiry to the managed limit; true when anything
/// changed.
fn reconcile(data: &mut Devices, at: u64, minutes: u32) -> bool {
    let mut changed = false;
    for device in &mut data.devices {
        if device.scope != Scope::Control {
            if device.scope_expires.is_some() {
                device.scope_expires = None;
                changed = true;
            }
            continue;
        }
        if device.scope_expires.is_some_and(|expires| at >= expires) {
            device.scope = Scope::View;
            device.scope_expires = None;
            changed = true;
            continue;
        }
        let target = if minutes == 0 {
            None
        } else {
            let limit = at.saturating_add(u64::from(minutes).saturating_mul(60));
            Some(device.scope_expires.map_or(limit, |old| old.min(limit)))
        };
        if device.scope_expires != target {
            device.scope_expires = target;
            changed = true;
        }
    }
    changed
}

fn effective_scope(device: &StoredDevice, at: u64) -> Scope {
    if device.scope == Scope::Control && device.scope_expires.is_some_and(|expires| at >= expires) {
        return Scope::View;
    }
    device.scope
}

/// Paired devices, read once and written on every change.
pub(crate) struct Store {
    file: PathBuf,
    stamp: Option<Stamp>,
    data: Devices,
}

/// Every save renames a new file into place, so the inode changes on each
/// write even when mtime and length do not.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

#[cfg(unix)]
fn inode_of(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(not(unix))]
fn inode_of(_meta: &std::fs::Metadata) -> u64 {
    0
}

fn stamp_of(file: &Path) -> Stamp {
    match std::fs::symlink_metadata(file) {
        Ok(meta) => Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
            inode: inode_of(&meta),
        },
        Err(_) => Stamp {
            modified: None,
            len: 0,
            inode: 0,
        },
    }
}

impl Store {
    /// A missing or damaged file means no devices: a damaged file never
    /// grants access.
    pub(super) fn load(data: &Path) -> Self {
        let file = data.join(DEVICES_FILE);
        let stamp = stamp_of(&file);
        let mut data = terminator_core::secret_file::read_secret(&file)
            .ok()
            .flatten()
            .and_then(|bytes| {
                let bytes = Zeroizing::new(bytes);
                serde_json::from_slice(&bytes).ok()
            })
            .unwrap_or_default();
        let changed = sanitize_devices(&mut data);
        let mut store = Self {
            file,
            stamp: Some(stamp),
            data,
        };
        if changed {
            let _ = store.save();
        }
        store
    }

    /// Reloads the shared file when another generation changed it (a
    /// pairing, revoke, scope or APNs token change).
    pub(super) fn reload_if_changed(&mut self) {
        let stamp = stamp_of(&self.file);
        if self.stamp == Some(stamp) {
            return;
        }
        let mut data = terminator_core::secret_file::read_secret(&self.file)
            .ok()
            .flatten()
            .and_then(|bytes| {
                let bytes = Zeroizing::new(bytes);
                serde_json::from_slice(&bytes).ok()
            })
            .unwrap_or_default();
        let changed = sanitize_devices(&mut data);
        self.data = data;
        self.stamp = Some(stamp);
        if changed {
            let _ = self.save();
        }
    }

    /// The list the daemon signs for the relay.
    pub(super) fn list(&self) -> DeviceList {
        DeviceList {
            version: self.data.version,
            devices: self
                .data
                .devices
                .iter()
                .map(|d| DeviceEntry {
                    id: d.id.clone(),
                    public_key: d.public_key.clone(),
                    name: d.name.clone(),
                })
                .collect(),
        }
    }

    pub(crate) fn find(&self, id: &str) -> Option<&StoredDevice> {
        self.data.devices.iter().find(|d| d.id == id)
    }

    pub(super) fn devices(&self) -> impl Iterator<Item = &StoredDevice> {
        self.data.devices.iter()
    }

    /// Status rows without key material.
    pub(super) fn views(&self, online: &[String]) -> Vec<Device> {
        let at = now();
        self.devices()
            .map(|d| {
                let scope = effective_scope(d, at);
                Device {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    created: d.created,
                    push: d.apns_token.is_some(),
                    online: online.contains(&d.id),
                    scope,
                    scope_expires: (scope == Scope::Control)
                        .then_some(d.scope_expires)
                        .flatten(),
                }
            })
            .collect()
    }

    /// Adds (or replaces) a device and returns its id. The oldest device
    /// goes first when the list is full.
    pub(super) fn add(
        &mut self,
        entry: DeviceEntry,
        created: u64,
        push_key: &[u8; 32],
    ) -> Result<String> {
        let id = entry.id.clone();
        self.change(move |devices| {
            devices.retain(|d| d.id != entry.id);
            devices.push(StoredDevice {
                id: entry.id,
                public_key: entry.public_key,
                name: entry.name,
                created,
                push_key: b64(push_key),
                apns_token: None,
                push_seq: 0,
                scope: Scope::default(),
                scope_expires: None,
            });
            let extra = devices.len().saturating_sub(MAX_DEVICES);
            devices.drain(..extra);
        })?;
        Ok(id)
    }

    /// Removes a device. `false` when there was none with this id.
    pub(super) fn revoke(&mut self, id: &str) -> Result<bool> {
        self.mutate(|data| {
            let before = data.devices.len();
            data.devices.retain(|d| d.id != id);
            if data.devices.len() == before {
                return Ok(false);
            }
            data.version = data.version.checked_add(1).context("Device version")?;
            Ok(true)
        })
    }

    /// Sets or clears (empty token) a device's APNs token. The device list
    /// the relay holds does not change.
    pub(super) fn set_apns(&mut self, id: &str, token: &str) -> Result<()> {
        self.mutate(|data| {
            let device = find_mut(data, id)?;
            device.apns_token = (!token.is_empty()).then(|| token.to_owned());
            Ok(())
        })
    }

    /// Sets a device's scope. The device list the relay holds does not
    /// change: the relay never sees scopes.
    #[cfg(test)]
    pub(super) fn set_scope(&mut self, id: &str, scope: Scope) -> Result<()> {
        self.set_scope_until(id, scope, None)
    }

    /// Reconciles existing Full control devices with the current managed
    /// policy: clamps their expiry to now + minutes, clears an old expiry when
    /// the policy has no limit, and downgrades expired Full control to View.
    pub(super) fn reconcile_policy(&mut self, at: u64, minutes: u32) -> Result<bool> {
        self.mutate(|data| Ok(reconcile(data, at, minutes)))
    }

    /// Sets a scope and, for Full control, an optional Unix expiry time.
    /// Changing to a lower scope clears the expiry.
    pub(super) fn set_scope_until(
        &mut self,
        id: &str,
        scope: Scope,
        expires: Option<u64>,
    ) -> Result<()> {
        self.mutate(|data| {
            let device = find_mut(data, id)?;
            device.scope = scope;
            device.scope_expires = if scope == Scope::Control {
                expires
            } else {
                None
            };
            Ok(())
        })
    }

    /// A device's effective scope; Notices for an unknown device. An expired
    /// Full control drops to View.
    pub(super) fn scope(&self, id: &str) -> Scope {
        self.find(id)
            .map(|device| effective_scope(device, now()))
            .unwrap_or_default()
    }

    /// The next push `seq` of a device, saved before it is used.
    pub(super) fn next_seq(&mut self, id: &str) -> Result<u64> {
        self.mutate(|data| {
            let device = find_mut(data, id)?;
            device.push_seq = device.push_seq.checked_add(1).context("Push seq")?;
            Ok(device.push_seq)
        })
    }

    /// A new, higher list version for a new relay connection. The relay
    /// accepts only a strictly higher version than the one it holds.
    pub(super) fn bump_version(&mut self) -> Result<()> {
        self.change(|_| {})
    }

    /// The current signed pairing-frame version.
    pub(super) fn pairing_version(&self) -> u64 {
        self.data.pairing_version
    }

    /// Saves a signed pairing-frame version before its frame is sent.
    /// A failed save leaves the in-memory version unchanged so a retry
    /// never reuses a version the relay has already seen.
    pub(super) fn set_pairing_version(&mut self, version: u64) -> Result<()> {
        self.mutate(|data| {
            data.pairing_version = data.pairing_version.max(version);
            Ok(())
        })
    }

    /// A device list change: a new, higher version.
    fn change(&mut self, edit: impl FnOnce(&mut Vec<StoredDevice>)) -> Result<()> {
        self.mutate(|data| {
            edit(&mut data.devices);
            data.version = data.version.checked_add(1).context("Device version")?;
            Ok(())
        })
    }

    /// One write: under the cross-generation file lock, re-read the file,
    /// edit and save. Another generation's write (a newer push `seq`, a
    /// revoke, a scope) is never overwritten by a stale in-memory copy. A
    /// failed read, edit or save leaves the in-memory copy unchanged.
    fn mutate<T>(&mut self, edit: impl FnOnce(&mut Devices) -> Result<T>) -> Result<T> {
        let _lock = self.lock()?;
        let mut data = self.read_fresh()?;
        let value = edit(&mut data)?;
        let previous = std::mem::replace(&mut self.data, data);
        if let Err(error) = self.save() {
            self.data = previous;
            return Err(error);
        }
        Ok(value)
    }

    fn lock(&self) -> Result<std::fs::File> {
        let path = self.file.with_file_name(DEVICES_LOCK);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        fs2::FileExt::lock_exclusive(&file)?;
        Ok(file)
    }

    /// The file as saved now. A missing file is empty; an unreadable or
    /// corrupt one is an error, so a write never replaces it with nothing.
    fn read_fresh(&self) -> Result<Devices> {
        let Some(bytes) = terminator_core::secret_file::read_secret(&self.file)? else {
            return Ok(Devices::default());
        };
        let bytes = Zeroizing::new(bytes);
        let mut data: Devices = serde_json::from_slice(&bytes).context("Device file")?;
        sanitize_devices(&mut data);
        Ok(data)
    }

    fn save(&mut self) -> Result<()> {
        sanitize_devices(&mut self.data);
        let bytes = Zeroizing::new(serde_json::to_vec_pretty(&self.data)?);
        // The shared helper refuses links and other owners, and makes the
        // file 0600.
        terminator_core::secret_file::write_secret(&self.file, &bytes[..])?;
        self.stamp = Some(stamp_of(&self.file));
        Ok(())
    }
}
