//! A space's API keys of the keyed connector providers (`fred`, `arad`,
//! `tiingo`, `twelvedata`): encrypted under `ANALYSIS__SECRET_KEY` with the
//! space and provider as associated data; set by the instance admin over
//! the CLI only, read by the series sync.

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::connectors::Provider;
use crate::crypto::{Field, SecretKey};
use crate::space::repo::connector_keys as repo;

/// Stores (or replaces) the key of `provider`.
pub async fn set(
    db: &impl ConnectionTrait,
    key: &SecretKey,
    space_id: Uuid,
    provider: Provider,
    secret: &str,
) -> Result<()> {
    let sealed = key.encrypt(space_id, Field::ConnectorKey(provider), secret)?;
    repo::upsert(db, space_id, provider.as_str(), sealed, Utc::now())
        .await
        .context("store the connector key")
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

/// The decrypted key of `provider` (`None`: not set).
pub async fn get(
    db: &impl ConnectionTrait,
    key: &SecretKey,
    space_id: Uuid,
    provider: Provider,
) -> Result<Option<String>> {
    let Some(row) = repo::find(db, space_id, provider.as_str())
        .await
        .context("read the connector key")?
    else {
        return Ok(None);
    };
    key.decrypt(space_id, Field::ConnectorKey(provider), &row.secret)
        .map(Some)
}
