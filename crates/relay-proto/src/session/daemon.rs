//! Daemon (responder) side of the session handshake.

use super::{BindPayload, MESSAGE2_HANDSHAKE_LEN, Transport, builder_state};
use crate::control::{DeviceList, clean_device_name};
use crate::keys::{self, unb64};
use crate::pairing::PairingSecret;
use crate::{Error, Result, Signer};

/// What the daemon accepts as the phone bind.
#[derive(Debug, Clone, Copy)]
pub enum Expect<'a> {
    /// A paired device: its key must be in this list.
    Paired(&'a DeviceList),
    /// A pairing session: name and `mac` over the QR secret are required.
    Pairing(&'a PairingSecret),
}

/// A verified phone bind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceBind {
    pub public_key: Vec<u8>,
    pub device_id: String,
    /// Set only while pairing.
    pub name: Option<String>,
}

/// Responder after message 2 and the daemon bind are written.
#[derive(Debug)]
pub struct DaemonHandshake {
    transport: Transport,
}

impl DaemonHandshake {
    /// Reads message 1 and returns message 2: the Noise handshake message
    /// followed by the encrypted daemon bind, in one data frame.
    pub fn respond(room_id: &str, msg1: &[u8], signer: &dyn Signer) -> Result<(Self, Vec<u8>)> {
        let mut state = builder_state(room_id, false)?;
        let mut payload = vec![0u8; msg1.len()];
        if state.read_message(msg1, &mut payload)? != 0 {
            return Err(Error::BadFrame("message 1 payload must be empty".into()));
        }
        let mut msg2 = vec![0u8; 96];
        let len = state.write_message(&[], &mut msg2)?;
        if len != MESSAGE2_HANDSHAKE_LEN {
            return Err(Error::Noise("unexpected message 2 length".into()));
        }
        msg2.truncate(len);
        let mut transport = Transport::from_handshake(state, room_id)?;
        let bind = BindPayload::sign(signer, room_id, transport.handshake_hash())?;
        msg2.extend(transport.encrypt_json(&bind)?);
        Ok((Self { transport }, msg2))
    }

    pub fn handshake_hash(&self) -> &[u8] {
        self.transport.handshake_hash()
    }

    /// The 6-digit code to show beside "Approve iPhone NAME?".
    pub fn sas(&self) -> String {
        self.transport.sas()
    }

    /// Reads message 4 and checks it as `expect` says.
    pub fn read_device_bind(
        mut self,
        ciphertext: &[u8],
        expect: Expect<'_>,
    ) -> Result<(Transport, DeviceBind)> {
        let bind: BindPayload = self.transport.decrypt_json(ciphertext)?;
        let room_id = self.transport.room_id().to_owned();
        let hash = self.transport.handshake_hash().to_vec();
        let public_key = bind.verify(&room_id, &hash)?;
        let device_id = keys::device_id(&public_key)?;
        // Both roles sign the same `bind` context: a phone could echo the
        // daemon's own bind from message 2. A device key is never the
        // daemon key.
        if device_id == room_id {
            return Err(Error::WrongPeer);
        }
        let name = match expect {
            Expect::Paired(list) => {
                list.find_key(&public_key).ok_or(Error::WrongPeer)?;
                None
            }
            Expect::Pairing(secret) => {
                let mac = bind.mac.as_deref().ok_or(Error::BadMac)?;
                secret.verify_mac(&room_id, &hash, &unb64(mac)?)?;
                let name = clean_device_name(bind.name.as_deref().unwrap_or_default());
                Some(if name.trim().is_empty() {
                    "iPhone".to_owned()
                } else {
                    name
                })
            }
        };
        Ok((
            self.transport,
            DeviceBind {
                public_key,
                device_id,
                name,
            },
        ))
    }
}
