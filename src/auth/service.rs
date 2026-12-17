//! Sessions and the database side of a login: pending logins, the user upsert,
//! the access policy at login and the new session, in one transaction.

use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use crate::auth::claims::Claims;
use crate::auth::repo::{self, LoginStateModel};
use crate::auth::session::{expiry, needs_touch};
use crate::space::access::AccessMode;
use crate::space::repo::{SpaceModel, UserModel, users};
use crate::space::service::login;
use crate::token;

/// A new session for `user_id` in a `mode` space; returns the cookie value and its expiry.
pub async fn create_session(
    db: &impl ConnectionTrait,
    user_id: Uuid,
    mode: AccessMode,
) -> Result<(String, DateTime<Utc>)> {
    let token = token::random()?;
    let now = Utc::now();
    let expires_at = expiry(mode, now, now);
    repo::insert_session(db, user_id, token::digest(&token), now, expires_at)
        .await
        .context("insert session")?;
    Ok((token, expires_at))
}

pub struct Found {
    pub user: UserModel,
    /// `Some(new expiry)`: it moved, the response re-sets the cookie.
    pub touched: Option<DateTime<Utc>>,
}

/// The live session of `token` of a user of `space`, sliding its expiry when
/// due. A session of another space, or of a user of another issuer than the
/// space's current one, is no session here; in `idp` mode neither is one older
/// than [`IDP_MAX_AGE`](crate::auth::session::IDP_MAX_AGE) (also one created
/// before the switch).
pub async fn lookup_session(
    db: &DatabaseConnection,
    token: &str,
    space: &SpaceModel,
) -> Result<Option<Found>> {
    let now = Utc::now();
    let found = repo::live_session(db, token::digest(token), now, space.id, &space.oidc_issuer)
        .await
        .context("look up session")?;
    let Some((s, Some(user))) = found else {
        return Ok(None);
    };
    let limit = expiry(space.access_mode, s.created_at, now);
    if limit <= now {
        return Ok(None);
    }
    let mut touched = None;
    if needs_touch(s.last_seen_at, now) || limit < s.expires_at {
        repo::touch_session(db, s, now, limit)
            .await
            .context("touch session")?;
        touched = Some(limit);
    }
    Ok(Some(Found { user, touched }))
}

/// Ends every session of `user_id` (access revoked by the IdP).
pub async fn end_sessions_of_user(db: &impl ConnectionTrait, user_id: Uuid) -> Result<()> {
    repo::delete_sessions_of_user(db, user_id)
        .await
        .context("delete sessions")
}

/// Ends the sessions of the users of `space_id` from `issuer` (the space's issuer changed).
pub async fn end_sessions_of_issuer(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    issuer: &str,
) -> Result<u64> {
    repo::delete_sessions_of_issuer(db, space_id, issuer)
        .await
        .context("delete sessions of the old issuer")
}

/// Ends the session of `token` (logout).
pub async fn end_session(db: &DatabaseConnection, token: &str) -> Result<()> {
    repo::delete_session(db, token::digest(token))
        .await
        .context("delete session")
}

/// A started login of `space_id`, valid for `ttl`.
pub struct PendingLogin {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
    pub return_to: String,
}

pub async fn start_login(
    db: &DatabaseConnection,
    space_id: Uuid,
    p: PendingLogin,
    ttl: TimeDelta,
) -> Result<()> {
    repo::insert_login_state(
        db,
        LoginStateModel {
            state: p.state,
            space_id,
            nonce: p.nonce,
            pkce_verifier: p.pkce_verifier,
            return_to: p.return_to,
            expires_at: Utc::now() + ttl,
        },
    )
    .await
    .context("insert pending login")
}

/// Consumes the pending login `state` of the space whatever happens next: a
/// state is single-use, and only its own space finishes it. Expired → error.
pub async fn consume_login(
    db: &DatabaseConnection,
    space_id: Uuid,
    state: &str,
) -> Result<LoginStateModel> {
    let pending = repo::consume_login_state(db, space_id, state)
        .await
        .context("consume login state")?
        .context("unknown or used login state")?;
    anyhow::ensure!(pending.expires_at > Utc::now(), "login state expired");
    Ok(pending)
}

/// Upserts the user of the verified `claims`, applies the owner grant and the
/// access policy, and opens a session; returns the user, the session token and
/// its expiry.
pub async fn complete_login(
    db: &DatabaseConnection,
    space: &SpaceModel,
    issuer: &str,
    claims: Claims,
) -> Result<(UserModel, String, DateTime<Utc>)> {
    let txn = db.begin().await.context("begin")?;
    let login = users::Login {
        space_id: space.id,
        issuer: issuer.to_string(),
        subject: claims.sub,
        email: claims.email,
        email_verified: claims.email_verified,
        name: claims.name,
    };
    let user = users::upsert_login(&txn, login, Utc::now())
        .await
        .context("upsert user")?;
    let user = login::on_login(&txn, space, user, &claims.roles).await?;
    let (token, expires_at) = create_session(&txn, user.id, space.access_mode).await?;
    txn.commit().await.context("commit login")?;
    Ok((user, token, expires_at))
}
