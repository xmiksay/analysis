//! API tokens (`an_{prefix}_{secret}`): per space, with a role (never owner),
//! valid only as Bearer on their own space's host. Only the digest is stored;
//! the secret is shown once, at creation. Tokens are for content access: they
//! cannot manage tokens, invitations, members or the space (`User*` extractors).
//!
//! In `idp` mode the app learns roles only at login, so a token lives only
//! while its creator does: the creator must still exist, hold a role ≥ the
//! token's and have logged in within [`IDP_CREATOR_LOGIN_MAX`]. A token
//! without a creator (deleted user) is refused there.

use std::collections::HashMap;

use anyhow::Context as _;
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use crate::auth::Actor;
use crate::auth::session::TOUCH_EVERY;
use crate::error::AppError;
use crate::extract;
use crate::space::access::AccessMode;
use crate::space::repo::tokens::{self as repo, NewToken, TokenModel};
use crate::space::repo::{UserModel, users};
use crate::space::role::{self, Role};
use crate::space::service::members;
use crate::token;

pub const NAME_MAX: usize = 100;
/// `idp` mode: a token stops working this long after its creator's last login.
pub const IDP_CREATOR_LOGIN_MAX: TimeDelta = TimeDelta::days(30);

/// Why an `idp` mode token of `role` is refused, given its creator (`None`: no
/// creator, or deleted); `None` when it is accepted.
pub(crate) fn idp_refusal(
    creator: Option<&UserModel>,
    role: Role,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    let Some(creator) = creator else {
        return Some("the token has no creator");
    };
    if creator.role < Some(role) {
        return Some("its creator's role is below the token's");
    }
    match creator.last_login_at {
        Some(at) if now - at < IDP_CREATOR_LOGIN_MAX => None,
        _ => Some("its creator has not logged in for 30 days"),
    }
}

/// The token's actor when `token` is a live API token of the space `slug`.
pub async fn authenticate(
    db: &DatabaseConnection,
    token: &str,
    slug: &str,
) -> anyhow::Result<Option<Actor>> {
    if !token::is_api_token(token) {
        return Ok(None);
    }
    let found = repo::by_digest(db, token::digest(token))
        .await
        .context("look up API token")?;
    let Some((t, Some(s))) = found else {
        return Ok(None);
    };
    if s.slug != slug {
        return Ok(None);
    }
    let now = Utc::now();
    if s.access_mode == AccessMode::Idp {
        let creator = match t.created_by {
            Some(id) => users::by_id(db, id)
                .await
                .context("look up the token's creator")?,
            None => None,
        };
        if let Some(why) = idp_refusal(creator.as_ref(), t.role, now) {
            tracing::debug!(space = %s.slug, token = %t.id, why, "API token refused (idp mode)");
            return Ok(None);
        }
    }
    let actor = Actor::Token {
        id: t.id,
        space_id: t.space_id,
        role: t.role,
    };
    if t.last_used_at.is_none_or(|at| now - at >= TOUCH_EVERY) {
        repo::touch(db, t, now).await.context("touch API token")?;
    }
    Ok(Some(actor))
}

/// `user_id` creates a token, capped by their role as of now (see
/// [`members::lock_member`]); returns it, its creator and the secret.
pub async fn create(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
    name: &str,
    role: Role,
) -> Result<(TokenModel, Option<UserModel>, String), AppError> {
    let name = extract::text("name", name, NAME_MAX)?;
    let (prefix, secret) = token::new_api_token()?;
    let txn = db.begin().await?;
    let (_, me) = members::lock_member(&txn, space_id, user_id).await?;
    role::check_token_role(me.role.ok_or(AppError::NotFound)?, role)?;
    let new = NewToken {
        space_id,
        name,
        role,
        prefix,
        token_digest: token::digest(&secret),
        created_by: Some(user_id),
    };
    let t = repo::insert(&txn, new).await?;
    txn.commit().await?;
    Ok((t, Some(me), secret))
}

/// The tokens of the space, newest first, with their creators.
pub async fn list(
    db: &DatabaseConnection,
    space_id: Uuid,
) -> Result<Vec<(TokenModel, Option<UserModel>)>, AppError> {
    let rows = repo::list(db, space_id).await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|t| t.created_by).collect();
    let creators: HashMap<Uuid, UserModel> = users::by_ids(db, space_id, ids)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    Ok(rows
        .into_iter()
        .map(|t| {
            let creator = t.created_by.and_then(|id| creators.get(&id).cloned());
            (t, creator)
        })
        .collect())
}

pub async fn revoke(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if repo::delete(db, space_id, id).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creator(role: Option<Role>, last_login: Option<DateTime<Utc>>) -> UserModel {
        let now = Utc::now();
        UserModel {
            id: Uuid::new_v4(),
            space_id: Uuid::new_v4(),
            issuer: "https://id.example.com".into(),
            subject: "s".into(),
            email: None,
            email_verified: false,
            name: None,
            role,
            created_at: now,
            updated_at: now,
            last_login_at: last_login,
        }
    }

    #[test]
    fn idp_tokens_live_on_their_creators_role_and_logins() {
        let now = Utc::now();
        let recent = Some(now - TimeDelta::days(29));
        let ok = creator(Some(Role::Editor), recent);
        assert_eq!(idp_refusal(Some(&ok), Role::Editor, now), None);
        assert_eq!(idp_refusal(Some(&ok), Role::Viewer, now), None);
        assert!(
            idp_refusal(Some(&ok), Role::Admin, now).is_some(),
            "role below the token's"
        );
        assert!(idp_refusal(None, Role::Viewer, now).is_some(), "no creator");
        let no_role = creator(None, recent);
        assert!(idp_refusal(Some(&no_role), Role::Viewer, now).is_some());
        let stale = creator(Some(Role::Owner), Some(now - IDP_CREATOR_LOGIN_MAX));
        assert!(
            idp_refusal(Some(&stale), Role::Viewer, now).is_some(),
            "30 days"
        );
        let never = creator(Some(Role::Owner), None);
        assert!(
            idp_refusal(Some(&never), Role::Viewer, now).is_some(),
            "never logged in"
        );
    }
}
