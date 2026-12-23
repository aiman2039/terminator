//! UniFFI exports for the iPhone app: the phone side of the Noise session only.
//!
//! The Swift app owns the relay wire (hello signing, pairing token, frames,
//! push decryption); this core runs Noise, the binds and the pairing `mac`.
//! The device key stays in the Secure Enclave: Swift implements [`NoiseSigner`].

use crate::pairing::PairingSecret;
use crate::session::{PairingProof, PhoneHandshake, Transport};
use crate::{Error, Result, Signer};
use std::sync::{Arc, Mutex};

mod term;
pub use term::{DetailsAnswer, OpenRequest, PermissionField, ShownPermission, TermOutput};

/// Errors seen by Swift. A Swift signer throws `Signer { reason }`
/// (for example Face ID cancelled).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum NoiseError {
    #[error("signer: {reason}")]
    Signer { reason: String },
    #[error("daemon key does not match the pinned fingerprint")]
    WrongDaemon,
    #[error("bad signature")]
    BadSignature,
    #[error("decrypt failed")]
    Decrypt,
    #[error("message too large")]
    TooLarge,
    #[error("wrong step: {reason}")]
    State { reason: String },
    #[error("{reason}")]
    Protocol { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for NoiseError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Signer {
            reason: error.reason,
        }
    }
}

impl From<Error> for NoiseError {
    fn from(error: Error) -> Self {
        match error {
            Error::Signer(reason) => Self::Signer { reason },
            Error::WrongPeer => Self::WrongDaemon,
            Error::BadSignature => Self::BadSignature,
            Error::Decrypt => Self::Decrypt,
            Error::TooLarge => Self::TooLarge,
            Error::State(reason) => Self::State { reason },
            other => Self::Protocol {
                reason: other.to_string(),
            },
        }
    }
}

type FfiResult<T> = std::result::Result<T, NoiseError>;

/// Secure Enclave P-256 key, implemented in Swift.
#[uniffi::export(callback_interface)]
pub trait NoiseSigner: Send + Sync {
    /// 33-byte compressed SEC1 public key (`compressedRepresentation`).
    fn public_key(&self) -> Vec<u8>;
    /// ECDSA P-256 SHA-256 over `message`, 64-byte `r||s` (`rawRepresentation`).
    /// Triggers Face ID.
    fn sign(&self, message: Vec<u8>) -> FfiResult<Vec<u8>>;
}

struct Foreign(Box<dyn NoiseSigner>);

impl Signer for Foreign {
    fn public_key(&self) -> Result<Vec<u8>> {
        Ok(self.0.public_key())
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>> {
        self.0
            .sign(message.to_vec())
            .map_err(|e| Error::Signer(e.to_string()))
    }
}

/// While pairing: the QR secret `S` and the name shown on the desktop.
#[derive(Clone, uniffi::Record)]
pub struct NoisePairing {
    pub secret: Vec<u8>,
    pub device_name: String,
}

impl std::fmt::Debug for NoisePairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NoisePairing")
            .field("secret", &"<redacted>")
            .field("device_name", &self.device_name)
            .finish()
    }
}

/// Result of `finish`: message 3 to send, and `h` (for the SAS code).
#[derive(Debug, Clone, uniffi::Record)]
pub struct NoiseHandshake {
    pub message3: Vec<u8>,
    pub handshake_hash: Vec<u8>,
}

enum Step {
    Idle,
    Started(PhoneHandshake),
    Open(Transport),
    Closed,
}

/// One phone session over one relay connection.
#[derive(uniffi::Object)]
pub struct NoiseSession {
    room_id: String,
    daemon_fingerprint: Vec<u8>,
    step: Mutex<Step>,
}

impl NoiseSession {
    fn with<T>(&self, run: impl FnOnce(&mut Step) -> Result<T>) -> FfiResult<T> {
        let mut step = self.step.lock().map_err(|_| NoiseError::State {
            reason: "session lock poisoned".into(),
        })?;
        Ok(run(&mut step)?)
    }

    fn transport<T>(&self, run: impl FnOnce(&mut Transport) -> Result<T>) -> FfiResult<T> {
        self.with(|step| match step {
            Step::Open(transport) => run(transport),
            _ => Err(Error::State("session not open".into())),
        })
    }

    fn read_message2(&self, handshake: &mut PhoneHandshake, message2: &[u8]) -> Result<()> {
        let fingerprint = <[u8; 32]>::try_from(self.daemon_fingerprint.as_slice())
            .map_err(|_| Error::Encoding("fingerprint must be 32 bytes".into()))?;
        handshake.read_message2(message2, &fingerprint).map(drop)
    }
}

/// Signs the device bind, with the pairing proof while pairing.
fn sign_bind(
    handshake: &mut PhoneHandshake,
    signer: &Foreign,
    pairing: Option<&NoisePairing>,
) -> Result<(Transport, Vec<u8>)> {
    let secret = pairing
        .map(|pairing| PairingSecret::from_slice(&pairing.secret))
        .transpose()?;
    let proof = secret
        .as_ref()
        .zip(pairing)
        .map(|(secret, pairing)| PairingProof {
            secret,
            device_name: &pairing.device_name,
        });
    handshake.finish(signer, proof)
}

#[uniffi::export]
impl NoiseSession {
    /// `daemon_fingerprint` is `SHA-256(daemon_pub)`, `daemon_pub` compressed SEC1.
    #[uniffi::constructor]
    pub fn new(room_id: String, daemon_fingerprint: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            room_id,
            daemon_fingerprint,
            step: Mutex::new(Step::Idle),
        })
    }

    /// Message 1, to send as a data frame.
    pub fn start(&self) -> FfiResult<Vec<u8>> {
        self.with(|step| {
            if !matches!(step, Step::Idle) {
                return Err(Error::State("already started".into()));
            }
            let (handshake, msg) = PhoneHandshake::start(&self.room_id)?;
            *step = Step::Started(handshake);
            Ok(msg)
        })
    }

    /// Reads message 2 (checks the daemon key against the fingerprint and its
    /// bind signature over `h`), signs the device bind (Face ID) and returns
    /// message 3. Any failure closes the session.
    pub fn finish(
        &self,
        message2: Vec<u8>,
        signer: Box<dyn NoiseSigner>,
        mut pairing: Option<NoisePairing>,
    ) -> FfiResult<NoiseHandshake> {
        let signer = Foreign(signer);
        let output = self.with(|step| {
            let Step::Started(handshake) = step else {
                return Err(Error::State("not started".into()));
            };
            let result = self
                .read_message2(handshake, &message2)
                .and_then(|()| sign_bind(handshake, &signer, pairing.as_ref()));
            match result {
                Ok((transport, message3)) => {
                    let handshake_hash = transport.handshake_hash().to_vec();
                    *step = Step::Open(transport);
                    Ok(NoiseHandshake {
                        message3,
                        handshake_hash,
                    })
                }
                Err(error) => {
                    *step = Step::Closed;
                    Err(error)
                }
            }
        });
        if let Some(pairing) = pairing.as_mut() {
            use zeroize::Zeroize as _;
            pairing.secret.zeroize();
        }
        output
    }

    /// Encrypts one application message.
    pub fn seal(&self, plaintext: Vec<u8>) -> FfiResult<Vec<u8>> {
        self.transport(|transport| transport.encrypt(&plaintext))
    }

    /// Decrypts one application message.
    pub fn open(&self, ciphertext: Vec<u8>) -> FfiResult<Vec<u8>> {
        self.transport(|transport| transport.decrypt(&ciphertext))
    }
}
