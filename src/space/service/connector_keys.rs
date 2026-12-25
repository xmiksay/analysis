//! A space's API keys of the keyed connector providers (`fred`, `arad`,
//! `tiingo`, `twelvedata`): encrypted under `ANALYSIS__SECRET_KEY` with the
//! space and provider as associated data; set by a space admin in the UI or
//! by the instance admin over the CLI, read by the series sync. Never readable
//! back: only the last 4 characters and who set it are kept in the clear.

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbErr, TransactionTrait};
use uuid::Uuid;

use crate::connectors::Provider;
use crate::crypto::{Field, SecretKey};
use crate::domain::authors::{self, Author};
use crate::error::AppError;
use crate::space::repo::connector_keys::{self as repo, KeyModel, KeyWrite};
use crate::space::scope::SpaceScope;

/// The shortest and longest key taken (UI and CLI alike).
const KEY_MIN: usize = 8;
const KEY_MAX: usize = 500;
/// The shortest key whose last 4 characters are kept: of a shorter one they
/// would give away too much of it (real keys are 32–40 characters).
const LAST4_MIN: usize = 16;

/// The keyed provider named `name`.
pub fn keyed(name: &str) -> Option<Provider> {
    Provider::parse(name).filter(|p| p.needs_key())
}

/// The keyed providers, in the order the UI lists them.
pub fn keyed_all() -> impl Iterator<Item = Provider> {
    Provider::ALL.into_iter().filter(|p| p.needs_key())
}

/// The last 4 characters of a key of at least [`LAST4_MIN`].
fn last4(secret: &str) -> Option<String> {
    let n = secret.chars().count();
    (n >= LAST4_MIN).then(|| secret.chars().skip(n - 4).collect())
}

/// A key as the UI or the CLI gives it, trimmed: 8–500 printable ASCII
/// characters without spaces (API keys are tokens). The error never carries
/// the key.
pub fn check_key(secret: &str) -> Result<&str, AppError> {
    let s = secret.trim();
    let n = s.chars().count();
    let reason = if n == 0 {
        "required"
    } else if !s.chars().all(|c| c.is_ascii_graphic()) {
        "invalid"
    } else if n < KEY_MIN {
        "too_short"
    } else if n > KEY_MAX {
        "too_long"
    } else {
        return Ok(s);
    };
    Err(AppError::field("key", reason))
}

/// Stores (or replaces) the key of `provider`, set by `by`; the series that
/// failed for their key are due at once. The stored row (as this write left
/// it) and how many series became due.
pub async fn set(
    db: &DatabaseConnection,
    key: &SecretKey,
    space_id: Uuid,
    provider: Provider,
    secret: &str,
    by: Author,
) -> Result<(KeyModel, u64)> {
    let write = KeyWrite {
        provider: provider.as_str(),
        secret: key.encrypt(space_id, Field::ConnectorKey(provider), secret)?,
        last4: last4(secret),
        set_by: by,
    };
    let txn = db.begin().await.context("begin")?;
    let row = repo::upsert(&txn, space_id, write, Utc::now())
        .await
        .context("store the connector key")?;
    let due = crate::domain::series::service::sync::key_set(&txn, space_id, provider)
        .await
        .context("make the series failed for their key due")?;
    txn.commit().await.context("commit")?;
    Ok((row, due))
}

/// [`set`] by the caller (the UI): the key checked by [`check_key`].
pub async fn set_by(
    db: &DatabaseConnection,
    key: &SecretKey,
    scope: &SpaceScope,
    provider: Provider,
    secret: &str,
) -> Result<(KeyModel, u64), AppError> {
    let secret = check_key(secret)?;
    let (user_id, token_id, label) = authors::actor(db, scope).await?;
    let by = Author::new(user_id, token_id, label);
    Ok(set(db, key, scope.space_id, provider, secret, by).await?)
}

/// Deletes the key of `provider`; `false` when there was none.
pub async fn unset(db: &impl ConnectionTrait, space_id: Uuid, provider: Provider) -> Result<bool> {
    let n = repo::delete(db, space_id, provider.as_str())
        .await
        .context("delete the connector key")?;
    Ok(n > 0)
}

/// The providers the space has a key of.
pub async fn names(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<String>> {
    Ok(repo::list(db, space_id)
        .await
        .context("list the connector keys")?
        .into_iter()
        .map(|k| k.provider)
        .collect())
}

/// Every keyed provider with its stored key, if any.
pub async fn states(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<Vec<(Provider, Option<KeyModel>)>, DbErr> {
    let rows = repo::list(db, space_id).await?;
    Ok(keyed_all()
        .map(|p| (p, rows.iter().find(|r| r.provider == p.as_str()).cloned()))
        .collect())
}

/// A stored key as the sync reads it.
#[derive(Debug)]
pub enum StoredKey {
    Missing,
    Readable(String),
    /// Stored, but it does not decrypt (the instance key changed).
    Unreadable(anyhow::Error),
}

/// The decrypted key of `provider`; `Err` only for the database.
pub async fn get(
    db: &impl ConnectionTrait,
    key: &SecretKey,
    space_id: Uuid,
    provider: Provider,
) -> Result<StoredKey, DbErr> {
    let Some(row) = repo::find(db, space_id, provider.as_str()).await? else {
        return Ok(StoredKey::Missing);
    };
    Ok(
        match key.decrypt(space_id, Field::ConnectorKey(provider), &row.secret) {
            Ok(k) => StoredKey::Readable(k),
            Err(e) => StoredKey::Unreadable(e),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(secret: &str) -> Option<String> {
        match check_key(secret) {
            Ok(_) => None,
            Err(AppError::Validation(f)) => f.get("key").cloned(),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn keys_are_checked_without_echoing_them() {
        assert_eq!(check_key("  abcd1234\n").expect("ok"), "abcd1234");
        assert_eq!(reason("   ").as_deref(), Some("required"));
        assert_eq!(reason("abc").as_deref(), Some("too_short"));
        assert_eq!(reason(&"a".repeat(501)).as_deref(), Some("too_long"));
        assert_eq!(reason("abcd 1234").as_deref(), Some("invalid"));
        assert_eq!(reason("abcd1234é").as_deref(), Some("invalid"));
        assert_eq!(reason(&"a".repeat(500)), None);
        let Err(e) = check_key("s3cret value") else {
            panic!("accepted")
        };
        assert!(!format!("{e:?}").contains("s3cret"));
    }

    #[test]
    fn last4_only_of_a_long_enough_key() {
        assert_eq!(last4("abcdefgh-ijk1234").as_deref(), Some("1234"));
        assert_eq!(last4("příliš-žluťoučký").as_deref(), Some("učký"));
        assert_eq!(last4("t1"), None);
        assert_eq!(last4("abcdefg-ijk1234"), None);
    }

    #[test]
    fn the_keyed_providers() {
        let names: Vec<_> = keyed_all().map(Provider::as_str).collect();
        assert_eq!(names, ["fred", "arad", "tiingo", "twelvedata"]);
        assert_eq!(keyed("tiingo"), Some(Provider::Tiingo));
        assert_eq!(keyed("cnb"), None);
        assert_eq!(keyed("yahoo"), None);
    }
}
