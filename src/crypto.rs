//! Encryption of per-space secrets (OIDC client secret, SMTP URL) at rest:
//! AES-256-GCM under `ANALYSIS__SECRET_KEY`, a random 96-bit nonce per value,
//! stored as `nonce || ciphertext || tag`. The associated data is the space id
//! and the field name, so a ciphertext copied into another row or another
//! column fails to decrypt instead of silently becoming that row's secret.
//!
//! Key rotation is not supported: a new key makes every stored secret
//! unreadable (re-enter them with `analysis space oidc set` / the settings UI).

use std::fmt;

use anyhow::{Context, Result, anyhow, ensure};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use uuid::Uuid;

pub const KEY_LEN: usize = 32;

/// Which column a ciphertext belongs to (part of the associated data).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    OidcClientSecret,
    SmtpUrl,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Self::OidcClientSecret => "oidc_client_secret",
            Self::SmtpUrl => "smtp_url",
        }
    }
}

/// The instance key. `Debug` never prints it.
#[derive(Clone)]
pub struct SecretKey([u8; KEY_LEN]);

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl SecretKey {
    pub fn new(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Standard base64 of exactly [`KEY_LEN`] bytes (`openssl rand -base64 32`).
    pub fn from_base64(raw: &str) -> Option<Self> {
        let bytes = STANDARD.decode(raw.trim()).ok()?;
        bytes.try_into().ok().map(Self)
    }

    fn key(&self) -> LessSafeKey {
        LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &self.0).expect("AES-256 accepts any 32-byte key"),
        )
    }

    pub fn encrypt(&self, space_id: Uuid, field: Field, plaintext: &str) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| anyhow!("system RNG: {e}"))?;
        let mut sealed = plaintext.as_bytes().to_vec();
        self.key()
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(space_id, field)),
                &mut sealed,
            )
            .map_err(|_| anyhow!("encrypt {}", field.name()))?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Fails for another key, another space or field, or a tampered value.
    pub fn decrypt(&self, space_id: Uuid, field: Field, stored: &[u8]) -> Result<String> {
        ensure!(
            stored.len() > NONCE_LEN,
            "{} is not a stored secret",
            field.name()
        );
        let (nonce, sealed) = stored.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).context("nonce")?;
        let mut buf = sealed.to_vec();
        let plain = self
            .key()
            .open_in_place(nonce, Aad::from(aad(space_id, field)), &mut buf)
            .map_err(|_| {
                anyhow!(
                    "decrypt {} (wrong ANALYSIS__SECRET_KEY or a value of another row)",
                    field.name()
                )
            })?;
        String::from_utf8(plain.to_vec()).context("decrypted secret is not UTF-8")
    }
}

fn aad(space_id: Uuid, field: Field) -> Vec<u8> {
    let mut aad = space_id.as_bytes().to_vec();
    aad.extend_from_slice(field.name().as_bytes());
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(b: u8) -> SecretKey {
        SecretKey::new([b; KEY_LEN])
    }

    #[test]
    fn round_trip_with_a_fresh_nonce_each_time() {
        let (k, id) = (key(7), Uuid::new_v4());
        let a = k
            .encrypt(id, Field::SmtpUrl, "smtps://u:p@h")
            .expect("seal");
        let b = k
            .encrypt(id, Field::SmtpUrl, "smtps://u:p@h")
            .expect("seal");
        assert_ne!(a, b, "random nonce");
        assert!(!a.windows(3).any(|w| w == b"u:p"), "not plaintext");
        assert_eq!(
            k.decrypt(id, Field::SmtpUrl, &a).expect("open"),
            "smtps://u:p@h"
        );
    }

    #[test]
    fn ciphertexts_cannot_move_between_rows_fields_or_keys() {
        let (k, id) = (key(7), Uuid::new_v4());
        let sealed = k
            .encrypt(id, Field::OidcClientSecret, "s3cret")
            .expect("seal");
        assert!(
            k.decrypt(Uuid::new_v4(), Field::OidcClientSecret, &sealed)
                .is_err()
        );
        assert!(k.decrypt(id, Field::SmtpUrl, &sealed).is_err());
        assert!(
            key(8)
                .decrypt(id, Field::OidcClientSecret, &sealed)
                .is_err()
        );
        let mut tampered = sealed.clone();
        if let Some(last) = tampered.last_mut() {
            *last ^= 1;
        }
        assert!(k.decrypt(id, Field::OidcClientSecret, &tampered).is_err());
        assert!(
            k.decrypt(id, Field::OidcClientSecret, &sealed[..NONCE_LEN])
                .is_err()
        );
    }

    #[test]
    fn key_from_base64_needs_exactly_32_bytes() {
        let ok = STANDARD.encode([1u8; 32]);
        assert!(SecretKey::from_base64(&ok).is_some());
        assert!(SecretKey::from_base64(&STANDARD.encode([1u8; 31])).is_none());
        assert!(SecretKey::from_base64("not base64!").is_none());
        assert_eq!(format!("{:?}", key(1)), "<redacted>");
    }
}
