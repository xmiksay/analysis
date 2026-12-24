//! A space's API keys of the keyed connector providers (`fred`, `arad`,
//! `tiingo`, `twelvedata`): encrypted under `ANALYSIS__SECRET_KEY` with the
//! space and provider as associated data; set by the instance admin over
//! the CLI only, read by the series sync.

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DbErr};
use uuid::Uuid;

use crate::connectors::Provider;
use crate::crypto::{Field, SecretKey};
use crate::space::repo::connector_keys as repo;

/// Stores (or replaces) the key of `provider`; the series that failed for
/// their key are due at once. How many.
pub async fn set(
    db: &impl ConnectionTrait,
    key: &SecretKey,
    space_id: Uuid,
    provider: Provider,
    secret: &str,
) -> Result<u64> {
    let sealed = key.encrypt(space_id, Field::ConnectorKey(provider), secret)?;
    repo::upsert(db, space_id, provider.as_str(), sealed, Utc::now())
        .await
        .context("store the connector key")?;
    crate::domain::series::service::sync::key_set(db, space_id, provider)
        .await
        .context("make the series failed for their key due")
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
