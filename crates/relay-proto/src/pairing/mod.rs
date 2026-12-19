//! Pairing secret, token, `mac`, SAS and the QR URL
//! `terminator://pair?r=RELAY_URL&room=ROOM_ID&s=B64(S)&fp=B64(SHA-256(daemon_pub))`.

use crate::keys::{self, b64, ctx, unb64_array};
use crate::{Error, Result};
use hmac::{Hmac, Mac as _};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// The 32-byte QR secret `S`, zeroized on drop.
#[derive(Clone, PartialEq, Eq, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct PairingSecret([u8; 32]);

impl std::fmt::Debug for PairingSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairingSecret(..)")
    }
}

fn hmac(key: &[u8], message: &[u8]) -> Result<[u8; 32]> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| Error::BadKey)?;
    mac.update(message);
    Ok(mac.finalize().into_bytes().into())
}

impl PairingSecret {
    pub fn generate() -> Self {
        Self(keys::random_bytes())
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        <[u8; 32]>::try_from(bytes)
            .map(Self)
            .map_err(|_| Error::Encoding("pairing secret must be 32 bytes".into()))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// `token = HMAC-SHA256(S, "token")`, sent in the pairing hello.
    pub fn token(&self) -> Result<[u8; 32]> {
        hmac(&self.0, b"token")
    }

    /// `mac = HMAC-SHA256(S, ctx("pair", room_id, h))`.
    pub fn mac(&self, room_id: &str, handshake_hash: &[u8]) -> Result<[u8; 32]> {
        hmac(&self.0, &ctx("pair", room_id, handshake_hash))
    }

    /// Constant-time check of a received `mac`.
    pub fn verify_mac(&self, room_id: &str, handshake_hash: &[u8], mac: &[u8]) -> Result<()> {
        let mut check = HmacSha256::new_from_slice(&self.0).map_err(|_| Error::BadKey)?;
        check.update(&ctx("pair", room_id, handshake_hash));
        check.verify_slice(mac).map_err(|_| Error::BadMac)
    }
}

/// 6-digit code: `u32_be(SHA-256(ctx("sas", room_id, h))[0..4]) mod 1_000_000`.
pub fn sas(room_id: &str, handshake_hash: &[u8]) -> String {
    let digest = keys::sha256(&ctx("sas", room_id, handshake_hash));
    let head = digest.first_chunk::<4>().copied().unwrap_or_default();
    let code = u32::from_be_bytes(head).checked_rem(1_000_000).unwrap_or(0);
    format!("{code:06}")
}

/// `wss://HOST[/base]/v1/rooms/ROOM_ID/ws` from an `https` or `wss` relay URL.
pub fn room_ws_url(relay: &str, room_id: &str) -> Result<String> {
    let mut url = url::Url::parse(relay).map_err(|e| Error::Encoding(e.to_string()))?;
    if !matches!(url.scheme(), "https" | "wss") || url.host_str().is_none() {
        return Err(Error::Encoding("relay must be https or wss".into()));
    }
    unb64_array::<16>(room_id)?;
    url.set_scheme("wss")
        .map_err(|()| Error::Encoding("relay scheme".into()))?;
    url.set_query(None);
    url.set_fragment(None);
    let base = url.path().trim_end_matches('/').to_owned();
    url.set_path(&format!("{base}/v1/rooms/{room_id}/ws"));
    Ok(url.into())
}

/// The pairing QR code contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingUrl {
    /// Relay base URL (`https://…` or `wss://…`).
    pub relay: String,
    pub room_id: String,
    pub secret: PairingSecret,
    /// `SHA-256(daemon_pub)`.
    pub fingerprint: [u8; 32],
}

impl PairingUrl {
    /// `terminator://pair?…` text for the QR code.
    pub fn to_url(&self) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("r", &self.relay)
            .append_pair("room", &self.room_id)
            .append_pair("s", &b64(self.secret.as_bytes()))
            .append_pair("fp", &b64(&self.fingerprint))
            .finish();
        format!("terminator://pair?{query}")
    }

    /// Parses and checks a scanned URL. The relay must be `https` or `wss`.
    pub fn parse(text: &str) -> Result<Self> {
        let parsed = url::Url::parse(text).map_err(|e| Error::Encoding(e.to_string()))?;
        if parsed.scheme() != "terminator" || parsed.host_str() != Some("pair") {
            return Err(Error::Encoding("not a terminator pairing link".into()));
        }
        let field = |name: &str| {
            parsed
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
                .ok_or_else(|| Error::Encoding(format!("missing {name}")))
        };
        let relay = field("r")?;
        let room_id = field("room")?;
        room_ws_url(&relay, &room_id)?;
        let mut secret_text = field("s")?;
        let secret_bytes = unb64_array::<32>(&secret_text);
        {
            use zeroize::Zeroize as _;
            secret_text.zeroize();
        }
        Ok(Self {
            relay,
            room_id,
            secret: PairingSecret::from_bytes(secret_bytes?),
            fingerprint: unb64_array(&field("fp")?)?,
        })
    }
}
