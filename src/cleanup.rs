//! Hourly purge of expired sessions, pending logins, invitations and owner grants.

use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::entity::{invitation, login_state, owner_grant, session};
use crate::space::access::OWNER_GRANT_TTL;

pub const INTERVAL: Duration = Duration::from_secs(3600);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub sessions: u64,
    pub logins: u64,
    pub invitations: u64,
    pub owner_grants: u64,
}

pub async fn purge(db: &DatabaseConnection) -> Result<Purged> {
    let now = Utc::now();
    let sessions = session::Entity::delete_many()
        .filter(session::Column::ExpiresAt.lte(now))
        .exec(db)
        .await
        .context("purge sessions")?
        .rows_affected;
    let logins = login_state::Entity::delete_many()
        .filter(login_state::Column::ExpiresAt.lte(now))
        .exec(db)
        .await
        .context("purge login states")?
        .rows_affected;
    let invitations = invitation::Entity::delete_many()
        .filter(invitation::Column::ExpiresAt.lte(now))
        .exec(db)
        .await
        .context("purge invitations")?
        .rows_affected;
    let owner_grants = owner_grant::Entity::delete_many()
        .filter(owner_grant::Column::CreatedAt.lte(now - OWNER_GRANT_TTL))
        .exec(db)
        .await
        .context("purge owner grants")?
        .rows_affected;
    Ok(Purged {
        sessions,
        logins,
        invitations,
        owner_grants,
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
