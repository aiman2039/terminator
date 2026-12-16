//! Phone (initiator) side of the session handshake.

use super::{BindPayload, MESSAGE2_HANDSHAKE_LEN, Transport, builder_state};
use crate::keys::{self, b64};
use crate::pairing::PairingSecret;
use crate::{Error, Result, Signer};

/// Extra proof in the phone bind while pairing.
#[derive(Debug, Clone, Copy)]
pub struct PairingProof<'a> {
    pub secret: &'a PairingSecret,
    pub device_name: &'a str,
}

enum Step {
    SentHello(Box<snow::HandshakeState>),
    Verified(Transport),
    Done,
}

/// Initiator state machine: `start` → `read_message2` → (show SAS while
/// pairing) → `finish`.
pub struct PhoneHandshake {
    room_id: String,
    step: Step,
}

impl PhoneHandshake {
    /// Begins a session; returns message 1.
    pub fn start(room_id: &str) -> Result<(Self, Vec<u8>)> {
        let mut state = builder_state(room_id, true)?;
        let mut msg = vec![0u8; 64];
        let len = state.write_message(&[], &mut msg)?;
        msg.truncate(len);
        Ok((
            Self {
                room_id: room_id.to_owned(),
                step: Step::SentHello(Box::new(state)),
            },
            msg,
        ))
    }

    fn take(&mut self) -> Step {
        std::mem::replace(&mut self.step, Step::Done)
    }

    /// Reads message 2: the Noise handshake message (48 bytes, empty payload)
    /// followed by the daemon bind as the first transport message. Checks the
    /// bind signature over the final `h` and the daemon key against the pinned
    /// fingerprint `SHA-256(daemon_pub)`. Returns the daemon public key.
    pub fn read_message2(&mut self, msg: &[u8], fingerprint: &[u8; 32]) -> Result<Vec<u8>> {
        let Step::SentHello(mut state) = self.take() else {
            return Err(Error::State("message 2 not expected".into()));
        };
        let (handshake, bind) = msg
            .split_at_checked(MESSAGE2_HANDSHAKE_LEN)
            .ok_or_else(|| Error::BadFrame("short message 2".into()))?;
        let mut payload = vec![0u8; handshake.len()];
        if state.read_message(handshake, &mut payload)? != 0 {
            return Err(Error::BadFrame("message 2 payload must be empty".into()));
        }
        let mut transport = Transport::from_handshake(*state, &self.room_id)?;
        let bind: BindPayload = transport.decrypt_json(bind)?;
        let daemon_pub = bind.verify(&self.room_id, transport.handshake_hash())?;
        if keys::fingerprint(&daemon_pub) != *fingerprint
            || keys::room_id(&daemon_pub)? != self.room_id
        {
            return Err(Error::WrongPeer);
        }
        self.step = Step::Verified(transport);
        Ok(daemon_pub)
    }

    /// Handshake hash, once message 2 is read and verified.
    pub fn handshake_hash(&self) -> Option<&[u8]> {
        match &self.step {
            Step::Verified(transport) => Some(transport.handshake_hash()),
            _ => None,
        }
    }

    /// The 6-digit code, only after the daemon key is verified.
    pub fn sas(&self) -> Result<String> {
        match &self.step {
            Step::Verified(transport) => Ok(transport.sas()),
            _ => Err(Error::State("daemon not verified yet".into())),
        }
    }

    /// Signs the device bind (Face ID on the iPhone) and returns the session and
    /// message 4. While pairing, `proof` adds the device name and the QR `mac`.
    pub fn finish(
        &mut self,
        signer: &dyn Signer,
        proof: Option<PairingProof<'_>>,
    ) -> Result<(Transport, Vec<u8>)> {
        let Step::Verified(mut transport) = self.take() else {
            return Err(Error::State("daemon not verified yet".into()));
        };
        let mut bind = BindPayload::sign(signer, &self.room_id, transport.handshake_hash())?;
        if let Some(proof) = proof {
            bind.name = Some(crate::control::clean_device_name(proof.device_name));
            bind.mac = Some(b64(&proof
                .secret
                .mac(&self.room_id, transport.handshake_hash())?));
        }
        let msg = transport.encrypt_json(&bind)?;
        Ok((transport, msg))
    }
}
