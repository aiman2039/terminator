//! Full details of one permission prompt (`permission-details-v1`).
//!
//! The phone asks for them when its permission screen opens, shows every
//! field, and signs a hash of what it showed. The daemon compares that hash
//! with its open prompt, so an Allow covers exactly the shown text.

use crate::keys::{b64, ctx, sha256, sign_checked, unb64, unb64_array, verify};
use crate::text::is_invisible;
use crate::{Error, Result, Signer};
use serde::{Deserialize, Serialize};

/// The daemon answers `permission_details` and an `allow` with `details`.
pub const CAPABILITY: &str = "permission-details-v1";
/// Most UTF-8 bytes of the tool name, field names and values together.
pub const MAX_BYTES: usize = 8 * 1024;
/// Most fields of one prompt.
pub const MAX_FIELDS: usize = 32;
const MAX_NAME: usize = 64;

/// One input field that changes what the tool call does.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    /// The exact text; line breaks and tabs are kept.
    pub value: String,
}

/// Never prints a value: it can hold file content.
impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Field({}, {} bytes)", self.name, self.value.len())
    }
}

/// `permission_details` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub tool: String,
    /// The prompt the fields belong to; `allow` echoes it.
    pub event_seq: u64,
    pub fields: Vec<Field>,
}

fn plain(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || is_invisible(c))
}

/// True when the phone can show the fields completely: within the limits,
/// not empty, and no hidden character (a line break and a tab are visible).
#[must_use]
pub fn showable(tool: &str, fields: &[Field]) -> bool {
    let bytes = fields.iter().fold(tool.len(), |sum, field| {
        sum.saturating_add(field.name.len())
            .saturating_add(field.value.len())
    });
    bytes <= MAX_BYTES
        && fields.len() <= MAX_FIELDS
        && !tool.is_empty()
        && plain(tool)
        && fields
            .first()
            .is_some_and(|field| !field.value.trim().is_empty())
        && fields.iter().all(|field| {
            !field.name.is_empty()
                && field.name.len() <= MAX_NAME
                && plain(&field.name)
                && field
                    .value
                    .chars()
                    .all(|c| matches!(c, '\n' | '\t') || !(c.is_control() || is_invisible(c)))
        })
}

/// SHA-256 of `ctx("permission-fields", "", part(tool) || part(name) ||
/// part(value) || …)` with `part(x) = len(x) as u32 BE || x`: no two field
/// lists have the same bytes.
#[must_use]
pub fn hash(tool: &str, fields: &[Field]) -> [u8; 32] {
    let mut bytes = Vec::new();
    let mut part = |text: &str| {
        let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
        bytes.extend_from_slice(&len.to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
    };
    part(tool);
    for field in fields {
        part(&field.name);
        part(&field.value);
    }
    sha256(&ctx("permission-fields", "", &bytes))
}

/// The wire form of a details hash: base64url, 43 characters.
#[must_use]
pub fn encode_hash(hash: &[u8; 32]) -> String {
    b64(hash)
}

/// Reads the `details` field of an `allow`.
pub fn decode_hash(text: &str) -> Result<[u8; 32]> {
    unb64_array(text)
}

/// What the signature of an Allow with full details covers. Its label
/// differs from [`PermissionAuth`](crate::app::PermissionAuth), so neither
/// signature is ever valid as the other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailsAuth<'a> {
    pub notice: &'a str,
    pub event_seq: u64,
    pub details: [u8; 32],
}

impl DetailsAuth<'_> {
    /// `ctx("permission-details", room_id, h || notice 0 || event_seq BE ||
    /// details hash)`. There is no choice byte: only an Allow has details.
    #[must_use]
    pub fn message(&self, room_id: &str, handshake_hash: &[u8]) -> Vec<u8> {
        let mut bytes = handshake_hash.to_vec();
        bytes.extend_from_slice(self.notice.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&self.event_seq.to_be_bytes());
        bytes.extend_from_slice(&self.details);
        ctx("permission-details", room_id, &bytes)
    }

    /// Phone side: base64url signature.
    pub fn sign(
        &self,
        signer: &dyn Signer,
        room_id: &str,
        handshake_hash: &[u8],
    ) -> Result<String> {
        let message = self.message(room_id, handshake_hash);
        Ok(b64(&sign_checked(signer, &message)?))
    }

    /// Daemon side: checks `sig` with the paired device key.
    pub fn verify(
        &self,
        public_key: &[u8],
        (room_id, handshake_hash): (&str, &[u8]),
        sig: &str,
    ) -> Result<()> {
        verify(
            public_key,
            &self.message(room_id, handshake_hash),
            &unb64(sig)?,
        )
    }
}

/// Checks the `details` field of an `allow`: empty or a hash.
pub(crate) fn check_hash(text: &str) -> Result<()> {
    if text.is_empty() || decode_hash(text).is_ok() {
        Ok(())
    } else {
        Err(Error::Invalid("bad details".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocalSigner;
    use crate::app::PermissionAuth;

    fn field(name: &str, value: &str) -> Field {
        Field {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn the_hash_changes_with_every_part_and_boundary() {
        let base = hash("Edit", &[field("a", "bc"), field("d", "e")]);
        for (tool, fields) in [
            ("Edi", vec![field("a", "bc"), field("d", "e")]),
            ("Edit", vec![field("ab", "c"), field("d", "e")]),
            ("Edit", vec![field("a", "bc")]),
            ("Edit", vec![field("d", "e"), field("a", "bc")]),
            ("Edit", vec![field("a", "bcd"), field("", "e")]),
            ("Edit", vec![field("a", "bc"), field("d", "e\n")]),
        ] {
            assert_ne!(hash(tool, &fields), base, "{tool} {fields:?}");
        }
    }

    #[test]
    fn only_text_that_shows_in_full_is_accepted() {
        let ok = |value: &str| showable("Edit", &[field("a", value)]);
        assert!(ok("line\n\tline"));
        for hidden in ["", " \n", "a\rb", "a\u{1b}[2K", "a\u{202e}b", "a\u{200b}"] {
            assert!(!ok(hidden), "{hidden:?}");
        }
        let free = MAX_BYTES - "Edit".len() - "a".len();
        assert!(ok(&"x".repeat(free)));
        assert!(!ok(&"x".repeat(free + 1)));
        // The limit is in bytes, not characters.
        assert!(!ok(&"é".repeat(free / 2 + 1)));
        assert!(!showable("Edit", &[]));
        assert!(!showable("Edit", &vec![field("a", "b"); MAX_FIELDS + 1]));
        assert!(!showable("Ed\u{202e}it", &[field("a", "b")]));
    }

    #[test]
    fn a_details_signature_and_a_plain_signature_never_replace_each_other() {
        let key = LocalSigner::generate();
        let public = key.public_key_bytes();
        let at = ("room", [5u8; 32]);
        let auth = DetailsAuth {
            notice: "n",
            event_seq: 7,
            details: [9; 32],
        };
        let old = PermissionAuth {
            notice: "n",
            event_seq: 7,
            allow: true,
        };
        let sig = auth.sign(&key, at.0, &at.1).unwrap();
        assert!(auth.verify(&public, (at.0, &at.1), &sig).is_ok());
        assert!(old.verify(&public, (at.0, &at.1), &sig).is_err());
        let old_sig = old.sign(&key, at.0, &at.1).unwrap();
        assert!(auth.verify(&public, (at.0, &at.1), &old_sig).is_err());
        for other in [
            DetailsAuth {
                details: [8; 32],
                ..auth
            },
            DetailsAuth {
                event_seq: 8,
                ..auth
            },
            DetailsAuth {
                notice: "m",
                ..auth
            },
        ] {
            assert!(other.verify(&public, (at.0, &at.1), &sig).is_err());
        }
        assert!(auth.verify(&public, ("other", &at.1), &sig).is_err());
        assert!(auth.verify(&public, (at.0, &[6; 32]), &sig).is_err());
    }

    #[test]
    fn debug_output_shows_no_value() {
        let text = format!("{:?}", field("content", "secret"));
        assert!(!text.contains("secret") && text.contains("6 bytes"));
    }
}
