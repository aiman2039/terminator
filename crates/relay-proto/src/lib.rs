//! Phone relay protocol core (`docs/PHONE_RELAY.md`, capability `remote-relay-v1`).
//!
//! Shared by the daemon (Rust) and the iPhone app (Swift through UniFFI, feature
//! `uniffi`). Pure functions and sans-IO state machines: no sockets, no files.
#![forbid(unsafe_code)]

pub mod app;
pub mod chat;
pub mod control;
mod error;
pub mod frame;
pub mod keys;
pub mod pairing;
pub mod permission;
pub mod push;
pub mod review;
pub mod session;
pub mod swarm;
pub mod term;
pub mod text;
pub mod vectors;

#[cfg(feature = "uniffi")]
pub mod ffi;

pub use error::{Error, RelayError, Result};
pub use keys::{LocalSigner, Signer};

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();
