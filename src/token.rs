//! Random credentials and their digests. Only SHA-256 digests reach the
//! database: a leaked table holds no usable session, invitation or API token.

use anyhow::{Context, Result};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// API token: `an_{PREFIX_LEN chars}_{SECRET_LEN chars}`, both `[a-z0-9]`.
pub const API_PREFIX_LEN: usize = 8;
pub const API_SECRET_LEN: usize = 40;
const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

pub fn digest(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// 256 random bits, base64url (43 chars): sessions, invitations, OIDC state / nonce / PKCE.
pub fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).context("read OS randomness")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// PKCE S256 code challenge of `verifier`.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Equality whose time does not depend on where `a` and `b` differ (lengths are not secret).
pub fn eq_ct(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && std::hint::black_box(a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y))) == 0
}

/// `len` chars of [`ALPHABET`], unbiased (rejection sampling).
fn alnum(len: usize) -> Result<String> {
    // 252 = 7 * 36: bytes above it would favour the first letters.
    const LIMIT: u8 = 252;
    let mut out = String::with_capacity(len);
    let mut buf = [0u8; 64];
    while out.len() < len {
        getrandom::fill(&mut buf).context("read OS randomness")?;
        for b in buf.iter().filter(|b| **b < LIMIT) {
            if out.len() == len {
                break;
            }
            out.push(char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]));
        }
    }
    Ok(out)
}

/// A new API token: `(prefix, full token)`. The prefix identifies it in lists.
pub fn new_api_token() -> Result<(String, String)> {
    new_prefixed("an")
}

/// A new feed token (`af_{prefix}_{secret}`, the API token's shape):
/// `(prefix, full token)`.
pub fn new_feed_token() -> Result<(String, String)> {
    new_prefixed("af")
}

fn new_prefixed(tag: &str) -> Result<(String, String)> {
    let prefix = alnum(API_PREFIX_LEN)?;
    let token = format!("{tag}_{prefix}_{}", alnum(API_SECRET_LEN)?);
    Ok((prefix, token))
}

/// `true` when `token` has the API token shape (checked before any DB lookup).
pub fn is_api_token(token: &str) -> bool {
    shaped("an", token).is_some()
}

/// The prefix of `token` when it has the feed token shape (checked before any
/// DB lookup).
pub fn feed_token_prefix(token: &str) -> Option<&str> {
    shaped("af", token)
}

/// The prefix of `token` when it is `{tag}_{prefix}_{secret}`.
fn shaped<'a>(tag: &str, token: &'a str) -> Option<&'a str> {
    let is_alnum = |s: &str| s.bytes().all(|b| ALPHABET.contains(&b));
    let rest = token.strip_prefix(tag)?.strip_prefix('_')?;
    let (prefix, secret) = rest.split_once('_')?;
    (prefix.len() == API_PREFIX_LEN
        && secret.len() == API_SECRET_LEN
        && is_alnum(prefix)
        && is_alnum(secret))
    .then_some(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_sha256() {
        assert_eq!(digest("abc").len(), 32);
        assert_eq!(digest("abc"), digest("abc"));
        assert_ne!(digest("abc"), digest("abd"));
    }

    #[test]
    fn constant_time_equality() {
        assert!(eq_ct(b"abc", b"abc"));
        assert!(eq_ct(b"", b""));
        assert!(!eq_ct(b"abc", b"abd"));
        assert!(!eq_ct(b"abc", b"ab"));
    }

    #[test]
    fn random_tokens_are_long_and_distinct() {
        let (a, b) = (random().expect("rng"), random().expect("rng"));
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
    }

    #[test]
    fn pkce_challenge_is_base64url_sha256() {
        // `printf %s VERIFIER | openssl dgst -sha256 -binary | base64 | tr '+/' '-_' | tr -d =`
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mJ0z9VhACK0rsVfUq0hA7KNaB3rbXE"),
            "l6LOmb6muRtCR0TQGamOpsjlbwVQgCNgZgp82MggSvc"
        );
    }

    #[test]
    fn api_token_has_the_documented_format() {
        let (prefix, token) = new_api_token().expect("rng");
        assert_eq!(prefix.len(), API_PREFIX_LEN);
        assert!(token.starts_with(&format!("an_{prefix}_")), "{token}");
        assert_eq!(token.len(), 3 + API_PREFIX_LEN + 1 + API_SECRET_LEN);
        assert!(is_api_token(&token));
    }

    #[test]
    fn rejects_malformed_api_tokens() {
        let secret = "a".repeat(API_SECRET_LEN);
        for bad in [
            String::new(),
            "an_".into(),
            format!("an_abcdefg_{secret}"),
            format!("xx_abcdefgh_{secret}"),
            format!("an_ABCDEFGH_{secret}"),
            format!("an_abcdefgh_{}", &secret[1..]),
            format!("an_abcdefgh-{secret}"),
            format!("an_abcdefgh_{}!", &secret[1..]),
        ] {
            assert!(!is_api_token(&bad), "{bad}");
        }
        assert!(is_api_token(&format!("an_abcdefgh_{secret}")));
    }

    #[test]
    fn feed_tokens_are_not_api_tokens() {
        let (prefix, token) = new_feed_token().expect("rng");
        assert!(token.starts_with(&format!("af_{prefix}_")), "{token}");
        assert_eq!(feed_token_prefix(&token), Some(prefix.as_str()));
        assert!(!is_api_token(&token));
        let (_, api) = new_api_token().expect("rng");
        assert_eq!(feed_token_prefix(&api), None);
        assert_eq!(feed_token_prefix("af_abcdefgh_short"), None);
        assert_eq!(feed_token_prefix(&format!("afx_{}", &token[3..])), None);
    }
}
