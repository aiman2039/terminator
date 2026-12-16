/// Every failure of the protocol core. The text never holds key material.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RelayError {
    #[error("bad encoding: {0}")]
    Encoding(String),
    #[error("bad key")]
    BadKey,
    #[error("bad signature")]
    BadSignature,
    #[error("public key does not match the pinned fingerprint")]
    WrongPeer,
    #[error("bad pairing code")]
    BadMac,
    #[error("frame too large")]
    TooLarge,
    #[error("bad frame: {0}")]
    BadFrame(String),
    #[error("noise: {0}")]
    Noise(String),
    #[error("wrong session step: {0}")]
    State(String),
    #[error("invalid message: {0}")]
    Invalid(String),
    #[error("push replay")]
    Replay,
    #[error("decrypt failed")]
    Decrypt,
    #[error("signer failed: {0}")]
    Signer(String),
}

/// Short name inside Rust. The UniFFI name is `RelayError`, so that Swift's
/// `Error` protocol is not shadowed.
pub type Error = RelayError;

pub type Result<T> = std::result::Result<T, Error>;

impl From<base64::DecodeError> for Error {
    fn from(error: base64::DecodeError) -> Self {
        Self::Encoding(error.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Encoding(error.to_string())
    }
}

impl From<snow::Error> for Error {
    fn from(error: snow::Error) -> Self {
        Self::Noise(error.to_string())
    }
}
