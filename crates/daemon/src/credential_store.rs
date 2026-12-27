//! OS credential store entries over `keyring-core`.
//!
//! The platform store is created once and the entry methods stay the same on
//! Linux, macOS and Windows.
use anyhow::Result;
use std::sync::OnceLock;

pub(crate) use keyring_core::Error;
pub(crate) type Entry = keyring_core::Entry;

fn init() -> keyring_core::Result<()> {
    #[cfg(target_os = "linux")]
    let store = zbus_secret_service_keyring_store::Store::new()?;
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new()?;
    #[cfg(target_os = "windows")]
    let store = windows_native_keyring_store::Store::new()?;
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    return Err(keyring_core::Error::NoDefaultStore);
    keyring_core::set_default_store(store);
    Ok(())
}

pub(crate) fn entry(service: &str, user: &str) -> Result<Entry> {
    static READY: OnceLock<Result<(), String>> = OnceLock::new();
    match READY.get_or_init(|| init().map_err(|error| error.to_string())) {
        Ok(()) => Ok(keyring_core::Entry::new(service, user)?),
        Err(error) => anyhow::bail!("{error}"),
    }
}
