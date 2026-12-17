//! The instance admin's operations behind `analysis space …` (`space::cli`
//! validates the flags and prints): create a space, replace its OIDC settings,
//! owner grants, the access mode, list and delete.

use anyhow::{Context, Result};
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use crate::auth::oidc::OidcConfig;
use crate::auth::service as auth;
use crate::crypto::{Field, SecretKey};
use crate::space::access::AccessMode;
use crate::space::repo::grants::{self, GrantModel};
use crate::space::repo::{self, NewSpace, SpaceModel, SpaceUpdate, users};
use crate::space::role::Role;

pub async fn find(db: &DatabaseConnection, slug: &str) -> Result<Option<SpaceModel>> {
    repo::by_slug(db, slug).await.context("look up space")
}

/// The space of `slug`, else an error naming it.
pub async fn existing(db: &DatabaseConnection, slug: &str) -> Result<SpaceModel> {
    find(db, slug)
        .await?
        .with_context(|| format!("no space {slug:?}"))
}

/// A pending owner grant: the next login with `email`, verified, within
/// `OWNER_GRANT_TTL` becomes owner. Granting again renews it.
pub async fn grant_owner(db: &impl ConnectionTrait, space_id: Uuid, email: &str) -> Result<()> {
    grants::upsert(db, space_id, email, Utc::now())
        .await
        .context("insert owner grant")
}

/// Creates the space (validated `slug` / `name`, checked `oidc`) with a pending
/// owner grant for `owner_email`, in one transaction.
pub async fn create(
    db: &DatabaseConnection,
    key: &SecretKey,
    slug: &str,
    name: String,
    oidc: &OidcConfig,
    owner_email: &str,
) -> Result<SpaceModel> {
    let id = Uuid::new_v4();
    let new = NewSpace {
        id,
        slug: slug.to_string(),
        name,
        oidc_issuer: oidc.issuer.clone(),
        oidc_client_id: oidc.client_id.trim().to_string(),
        oidc_client_secret: key.encrypt(
            id,
            Field::OidcClientSecret,
            oidc.client_secret.expose().trim(),
        )?,
    };
    let txn = db.begin().await.context("begin")?;
    let s = repo::insert(&txn, new).await.context("insert space")?;
    grant_owner(&txn, s.id, owner_email).await?;
    txn.commit().await.context("commit")?;
    Ok(s)
}

/// Replaces the OIDC settings of `s`; a changed issuer ends the sessions of the
/// old issuer's users. Returns how many sessions ended.
pub async fn set_oidc(
    db: &DatabaseConnection,
    key: &SecretKey,
    s: &SpaceModel,
    oidc: &OidcConfig,
) -> Result<u64> {
    let update = SpaceUpdate {
        oidc_issuer: Some(oidc.issuer.clone()),
        oidc_client_id: Some(oidc.client_id.trim().to_string()),
        oidc_client_secret: Some(key.encrypt(
            s.id,
            Field::OidcClientSecret,
            oidc.client_secret.expose().trim(),
        )?),
        ..Default::default()
    };
    let txn = db.begin().await.context("begin")?;
    repo::update(&txn, s.id, update)
        .await
        .context("update space")?;
    let ended = if s.oidc_issuer != oidc.issuer {
        auth::end_sessions_of_issuer(&txn, s.id, &s.oidc_issuer).await?
    } else {
        0
    };
    txn.commit().await.context("commit")?;
    Ok(ended)
}

/// The pending owner grants of the space by e-mail.
pub async fn owner_grants(db: &DatabaseConnection, space_id: Uuid) -> Result<Vec<GrantModel>> {
    grants::list(db, space_id)
        .await
        .context("list owner grants")
}

/// Deletes the pending owner grant of `email`; whether there was one.
pub async fn revoke_owner(db: &DatabaseConnection, space_id: Uuid, email: &str) -> Result<bool> {
    let n = grants::delete(db, space_id, email)
        .await
        .context("delete owner grant")?;
    Ok(n > 0)
}

/// Sets the access mode; the default role and the domain list (both already
/// validated) change only when given.
pub async fn set_mode(
    db: &DatabaseConnection,
    space_id: Uuid,
    mode: AccessMode,
    default_role: Option<Role>,
    domains: Option<Vec<String>>,
) -> Result<SpaceModel> {
    let update = SpaceUpdate {
        access_mode: Some(mode),
        default_role,
        allowed_email_domains: domains,
        ..Default::default()
    };
    repo::update(db, space_id, update)
        .await
        .context("update space")
}

/// Every space by slug with its member count.
pub async fn list(db: &DatabaseConnection) -> Result<Vec<(SpaceModel, u64)>> {
    let spaces = repo::all(db).await.context("list spaces")?;
    let mut out = Vec::with_capacity(spaces.len());
    for s in spaces {
        let members = users::count_members(db, s.id)
            .await
            .context("count members")?;
        out.push((s, members));
    }
    Ok(out)
}

pub async fn delete(db: &DatabaseConnection, space_id: Uuid) -> Result<()> {
    repo::delete(db, space_id).await.context("delete space")
}
