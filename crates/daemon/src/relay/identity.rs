//! The daemon relay identity key, a 0600 file in the shared data directory.
use anyhow::{Context, Result};
use std::path::Path;
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::keys;
use zeroize::Zeroizing;

const IDENTITY_FILE: &str = "relay-identity.key";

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
