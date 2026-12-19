//! Hourly purge of expired sessions, pending logins, invitations, owner
//! grants (the deletes: [`repo`]) and expired shares (their images and
//! documents cascade; the blob GC collects the blobs).

mod repo;

use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::DatabaseConnection;

use crate::space::access::OWNER_GRANT_TTL;

pub const INTERVAL: Duration = Duration::from_secs(3600);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub sessions: u64,
    pub logins: u64,
    pub invitations: u64,
    pub owner_grants: u64,
    pub shares: u64,
}

pub async fn purge(db: &DatabaseConnection) -> Result<Purged> {
    let now = Utc::now();
    let sessions = repo::sessions_expired(db, now)
        .await
        .context("purge sessions")?;
    let logins = repo::logins_expired(db, now)
        .await
        .context("purge login states")?;
    let invitations = repo::invitations_expired(db, now)
        .await
        .context("purge invitations")?;
    let owner_grants = repo::owner_grants_created_before(db, now - OWNER_GRANT_TTL)
        .await
        .context("purge owner grants")?;
    let shares = crate::shares::service::purge_expired(db)
        .await
        .context("purge shares")?;
    Ok(Purged {
        sessions,
        logins,
        invitations,
        owner_grants,
        shares,
    })
}

/// Runs [`purge`] now and every [`INTERVAL`]; a failure is logged and retried next round.
pub fn spawn(db: DatabaseConnection) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(INTERVAL);
        loop {
            tick.tick().await;
            match purge(&db).await {
                Ok(p) if p != Purged::default() => tracing::info!(?p, "purged expired rows"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %format!("{e:#}"), "cleanup failed"),
            }
        }
    })
}
