//! The file locks that order authorization changes and phone input across
//! daemon generations.
use anyhow::Result;
use fs2::FileExt;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::path::Path;

use super::Service;
use crate::server::relock;

pub(crate) struct AuthorizationLock(File);

impl Drop for AuthorizationLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

impl Service {
    /// Takes the cross-generation authorization lock.
    pub(crate) fn lock_authorization(&self) -> Result<AuthorizationLock> {
        Self::lock_file(&self.authorization_file)
    }

    /// Takes the authorization lock of one device.
    pub(crate) fn lock_device_authorization(&self, device: &str) -> Result<AuthorizationLock> {
        let name = hex::encode(Sha256::digest(device.as_bytes()));
        Self::lock_file(&self.data.join(format!("relay-auth-{name}.lock")))
    }

    /// Takes every authorization lock a Stop affects.
    pub(crate) fn lock_stop_devices(&self, device: Option<&str>) -> Result<Vec<AuthorizationLock>> {
        let devices: Vec<String> = if let Some(device) = device {
            vec![device.to_owned()]
        } else {
            let mut ids: Vec<String> = relock(&self.store)
                .devices()
                .map(|device| device.id.clone())
                .collect();
            ids.push(String::new());
            ids.sort();
            ids.dedup();
            ids
        };
        devices
            .iter()
            .map(|device| self.lock_device_authorization(device))
            .collect()
    }

    fn lock_file(path: &Path) -> Result<AuthorizationLock> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        file.lock_exclusive()?;
        Ok(AuthorizationLock(file))
    }
}
