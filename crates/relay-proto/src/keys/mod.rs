//! Keys, ids, `ctx` and base64url. All signatures are ECDSA P-256 SHA-256 as a
//! fixed 64-byte `r||s`; all public keys are 33-byte compressed SEC1.

use crate::{Error, Result};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use sha2::{Digest as _, Sha256};

/// Compressed SEC1 P-256 public key length.
pub const PUBLIC_KEY_LEN: usize = 33;
/// Fixed `r||s` signature length.
pub const SIGNATURE_LEN: usize = 64;
const CTX_PREFIX: &[u8] = b"terminator-relay/v1/";

/// base64url without padding.
pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decodes base64url without padding.
pub fn unb64(text: &str) -> Result<Vec<u8>> {
    Ok(URL_SAFE_NO_PAD.decode(text)?)
}

/// Decodes base64url into an exact-size array.
pub fn unb64_array<const N: usize>(text: &str) -> Result<[u8; N]> {
    <[u8; N]>::try_from(unb64(text)?)
        .map_err(|bytes| Error::Encoding(format!("expected {N} bytes, got {}", bytes.len())))
}

/// SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// `"terminator-relay/v1/" + label + 0x00 + room_id + 0x00 + bytes`.
pub fn ctx(label: &str, room_id: &str, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        CTX_PREFIX
            .len()
            .saturating_add(label.len())
            .saturating_add(room_id.len())
            .saturating_add(bytes.len())
            .saturating_add(2),
    );
    out.extend_from_slice(CTX_PREFIX);
    out.extend_from_slice(label.as_bytes());
    out.push(0);
    out.extend_from_slice(room_id.as_bytes());
    out.push(0);
    out.extend_from_slice(bytes);
    out
}

/// `base64url(SHA-256(pub)[0..16])`: 22 characters.
fn short_id(public_key: &[u8]) -> Result<String> {
    check_public_key(public_key)?;
    let digest = sha256(public_key);
    let head: &[u8; 16] = digest.first_chunk().ok_or(Error::BadKey)?;
    Ok(b64(head))
}

/// Room id of a daemon identity key.
pub fn room_id(daemon_pub: &[u8]) -> Result<String> {
    short_id(daemon_pub)
}

/// Device id of a device identity key.
pub fn device_id(device_pub: &[u8]) -> Result<String> {
    short_id(device_pub)
}

/// `SHA-256(daemon_pub)`, the pin carried in the pairing QR code.
pub fn fingerprint(public_key: &[u8]) -> [u8; 32] {
    sha256(public_key)
}

/// Accepts only a valid compressed SEC1 P-256 point.
pub fn check_public_key(public_key: &[u8]) -> Result<VerifyingKey> {
    if public_key.len() != PUBLIC_KEY_LEN {
        return Err(Error::BadKey);
    }
    VerifyingKey::from_sec1_bytes(public_key).map_err(|_| Error::BadKey)
}

/// Verifies a fixed 64-byte `r||s` ECDSA P-256 SHA-256 signature over `message`.
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<()> {
    use p256::ecdsa::signature::Verifier as _;
    let key = check_public_key(public_key)?;
    let signature = Signature::from_slice(signature).map_err(|_| Error::BadSignature)?;
    key.verify(message, &signature)
        .map_err(|_| Error::BadSignature)
}

/// Something that holds a P-256 identity key: an in-process key in the daemon,
/// the Secure Enclave (Face ID) on the iPhone.
pub trait Signer: Send + Sync {
    /// 33-byte compressed SEC1 public key.
    fn public_key(&self) -> Result<Vec<u8>>;
    /// ECDSA P-256 over SHA-256(`message`), fixed 64-byte `r||s`.
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>>;
}

/// Signs and checks that the signer returned a well-formed signature.
pub(crate) fn sign_checked(signer: &dyn Signer, message: &[u8]) -> Result<Vec<u8>> {
    let signature = signer.sign(message)?;
    if signature.len() != SIGNATURE_LEN {
        return Err(Error::Signer(format!(
            "signature is {} bytes, expected {SIGNATURE_LEN}",
            signature.len()
        )));
    }
    Ok(signature)
}

/// Public key of a signer, checked to be a compressed P-256 point.
pub(crate) fn signer_public_key(signer: &dyn Signer) -> Result<Vec<u8>> {
    let public_key = signer.public_key()?;
    check_public_key(&public_key)?;
    Ok(public_key)
}

/// In-process P-256 key (the daemon identity, tests).
#[derive(Clone)]
pub struct LocalSigner {
    key: SigningKey,
}

impl std::fmt::Debug for LocalSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LocalSigner(..)")
    }
}

impl LocalSigner {
    /// A new random key from the OS random source.
    pub fn generate() -> Self {
        // A random 32-byte scalar is valid except with negligible chance
        // (zero or above the curve order); draw again in that case.
        loop {
            if let Ok(signer) = Self::from_secret_bytes(&random_bytes::<32>()) {
                return signer;
            }
        }
    }

    /// Loads the 32-byte secret scalar (big endian).
    pub fn from_secret_bytes(secret: &[u8]) -> Result<Self> {
        SigningKey::from_slice(secret)
            .map(|key| Self { key })
            .map_err(|_| Error::BadKey)
    }

    /// The 32-byte secret scalar, for the 0600 identity file.
    pub fn secret_bytes(&self) -> [u8; 32] {
        self.key.to_bytes().into()
    }

    /// 33-byte compressed public key.
    pub fn public_key_bytes(&self) -> Vec<u8> {
        self.key
            .verifying_key()
            .to_sec1_point(true)
            .as_bytes()
            .to_vec()
    }

    /// 65-byte uncompressed public key (`0x04||x||y`), for WebCrypto `raw` import.
    pub fn public_key_uncompressed(&self) -> Vec<u8> {
        self.key
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec()
    }
}

impl Signer for LocalSigner {
    fn public_key(&self) -> Result<Vec<u8>> {
        Ok(self.public_key_bytes())
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>> {
        use p256::ecdsa::signature::Signer as _;
        let signature: Signature = self.key.sign(message);
        Ok(signature.to_bytes().to_vec())
    }
}

/// `len` random bytes from the OS.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    use rand_core::RngCore as _;
    let mut out = [0u8; N];
    rand_core::OsRng.fill_bytes(&mut out);
    out
}
