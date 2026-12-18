//! Invitations: single-use links (only the digest stored), valid 7 days. The
//! accept page is `/invite/{token}` on the space host: the invitee logs in
//! through the space's own provider, then accepts. In `idp` mode the IdP owns
//! the roles: invitations can be neither created nor accepted (409
//! `managed_by_idp`), only listed and revoked.

use anyhow::Context as _;
use chrono::{TimeDelta, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use crate::error::AppError;
use crate::extract;
use crate::host::Hosts;
use crate::space::access;
use crate::space::repo::invitations::{self as repo, InvitationModel, NewInvitation};
use crate::space::repo::{SpaceModel, users};
use crate::space::role::{self, Role};
use crate::space::service::{load, members};
use crate::token;

pub const TTL: TimeDelta = TimeDelta::days(7);

/// The accept page's URL for `token` on the space `slug`.
pub fn accept_url(hosts: &Hosts, slug: &str, token: &str) -> String {
    format!("{}/invite/{token}", hosts.space_url(slug))
}

/// Inserts an invitation; returns it with its secret token (never stored).
pub async fn insert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    email: String,
    role: Role,
    created_by: Option<Uuid>,
) -> anyhow::Result<(InvitationModel, String)> {
    let token = token::random()?;
    let now = Utc::now();
    let new = NewInvitation {
        space_id,
        email,
        role,
        token_digest: token::digest(&token),
        created_by,
        created_at: now,
        expires_at: now + TTL,
    };
    let model = repo::insert(db, new).await.context("insert invitation")?;
    Ok((model, token))
}

/// `user_id` invites `email` as `role`, capped by their role as of now (see
/// [`members::lock_member`]); returns the space, the invitation and its
/// secret token.
pub async fn create(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
    email: &str,
    role: Role,
) -> Result<(SpaceModel, InvitationModel, String), AppError> {
    let email = extract::email(email)?;
    let txn = db.begin().await?;
    let (space, me) = members::lock_member(&txn, space_id, user_id).await?;
    access::check_managed_here(space.access_mode)?;
    role::check_invite(me.role.ok_or(AppError::NotFound)?, role)?;
    let (inv, token) = insert(&txn, space.id, email, role, Some(user_id)).await?;
    txn.commit().await?;
    Ok((space, inv, token))
}

/// The pending invitations of the space, newest first.
pub async fn list(
    db: &DatabaseConnection,
    space_id: Uuid,
) -> Result<Vec<InvitationModel>, AppError> {
    Ok(repo::pending(db, space_id, Utc::now()).await?)
}

pub async fn revoke(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if repo::delete(db, space_id, id).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// The inviter must still be a member with at least the invitation's role, so a
/// demoted or removed member's invitation cannot restore their old role. The
/// CLI's invitations (`created_by` NULL) are the instance admin's and stay valid.
async fn creator_still_entitled(
    db: &impl ConnectionTrait,
    inv: &InvitationModel,
) -> Result<bool, AppError> {
    let Some(creator) = inv.created_by else {
        return Ok(true);
    };
    let u = users::in_space(db, inv.space_id, creator).await?;
    Ok(u.and_then(|u| u.role).is_some_and(|r| r >= inv.role))
}

/// The user `user_id` of `space_id` accepts the invitation of `token`; returns
/// the space and the user's role now (an existing member keeps the higher role).
pub async fn accept(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
    token: &str,
) -> Result<(SpaceModel, Role), AppError> {
    let txn = db.begin().await?;
    let space = load(&txn, space_id).await?;
    access::check_managed_here(space.access_mode)?;
    // Deleting it is what makes the link single-use, also under concurrent accepts.
    let inv = repo::consume(&txn, space.id, token::digest(token), Utc::now())
        .await?
        .ok_or(AppError::NotFound)?;
    if !creator_still_entitled(&txn, &inv).await? {
        // Stays consumed: it could only come back to life if its creator regained the role.
        txn.commit().await?;
        return Err(AppError::NotFound);
    }
    // Re-read: the role may have changed since the session was looked up.
    let me = users::by_id(&txn, user_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let role = match me.role {
        Some(r) if r >= inv.role => r,
        _ => {
            users::set_role(&txn, me, Some(inv.role)).await?;
            inv.role
        }
    };
    txn.commit().await?;
    tracing::info!(space = %space.slug, user = %user_id, role = role.as_str(), "invitation accepted");
    Ok((space, role))
}
