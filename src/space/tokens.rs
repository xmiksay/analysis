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
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::Actor;
use crate::auth::session::TOUCH_EVERY;
use crate::entity::{api_token, space, user};
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::space::access::AccessMode;
use crate::space::role::{self, Role};
use crate::space::scope::UserAdmin;
use crate::token;

pub const NAME_MAX: usize = 100;
/// `idp` mode: a token stops working this long after its creator's last login.
pub const IDP_CREATOR_LOGIN_MAX: TimeDelta = TimeDelta::days(30);

/// Why an `idp` mode token of `role` is refused, given its creator (`None`: no
/// creator, or deleted); `None` when it is accepted.
fn idp_refusal(
    creator: Option<&user::Model>,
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
    let found = api_token::Entity::find()
        .filter(api_token::Column::TokenDigest.eq(token::digest(token)))
        .find_also_related(space::Entity)
        .one(db)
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
            Some(id) => user::Entity::find_by_id(id)
                .one(db)
                .await
                .context("look up the token's creator")?,
            None => None,
        };
        if let Some(why) = idp_refusal(creator.as_ref(), t.role, now) {
            tracing::debug!(space = %s.slug, token = %t.id, why, "API token refused (idp mode)");
            return Ok(None);
        }
    }
    if t.last_used_at.is_none_or(|at| now - at >= TOUCH_EVERY) {
        let mut active: api_token::ActiveModel = t.clone().into();
        active.last_used_at = Set(Some(now));
        active.update(db).await.context("touch API token")?;
    }
    Ok(Some(Actor::Token {
        id: t.id,
        space_id: t.space_id,
        role: t.role,
    }))
}

/// Who created a token (in `idp` mode the token lives on their role and logins).
#[derive(Debug, Serialize, ToSchema)]
pub struct TokenCreator {
    pub id: Uuid,
    pub name: Option<String>,
    pub email: Option<String>,
    pub last_login_at: Option<DateTime<Utc>>,
}

impl From<&user::Model> for TokenCreator {
    fn from(u: &user::Model) -> Self {
        Self {
            id: u.id,
            name: u.name.clone(),
            email: u.email.clone(),
            last_login_at: u.last_login_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TokenInfo {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    /// Identifies the token in lists (`an_{prefix}_…`).
    pub prefix: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    /// `null` once the creator's user is deleted.
    pub created_by: Option<TokenCreator>,
}

impl TokenInfo {
    fn new(t: api_token::Model, creator: Option<&user::Model>) -> Self {
        Self {
            id: t.id,
            name: t.name,
            role: t.role,
            prefix: t.prefix,
            created_at: t.created_at,
            last_used_at: t.last_used_at,
            created_by: creator.map(TokenCreator::from),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateToken {
    pub name: String,
    /// ≤ your own role, never `owner`.
    pub role: Role,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedToken {
    pub token: TokenInfo,
    /// The full token, shown only in this response.
    pub secret: String,
}

#[utoipa::path(
    operation_id = "create_token",
    post, path = "/api/tokens", tag = "tokens", request_body = CreateToken,
    responses(
        (status = 201, description = "Created (admin+, not API tokens)", body = CreatedToken),
        (status = 403, description = "`forbidden`: role above your own, or an API token", body = ErrorBody),
        (status = 422, description = "`validation` (`name`, `role` = `owner_not_allowed`)", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    scope: UserAdmin,
    Body(body): Body<CreateToken>,
) -> Result<(StatusCode, Json<CreatedToken>), AppError> {
    let name = extract::text("name", &body.name, NAME_MAX)?;
    role::check_token_role(scope.role, body.role)?;
    let (prefix, secret) = token::new_api_token()?;
    let t = api_token::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(scope.space_id),
        name: Set(name),
        role: Set(body.role),
        prefix: Set(prefix),
        token_digest: Set(token::digest(&secret)),
        created_by: Set(Some(scope.user_id)),
        created_at: Set(Utc::now()),
        last_used_at: Set(None),
    }
    .insert(&state.db)
    .await?;
    let me = user::Entity::find_by_id(scope.user_id)
        .one(&state.db)
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedToken {
            token: TokenInfo::new(t, me.as_ref()),
            secret,
        }),
    ))
}

#[utoipa::path(
    operation_id = "list_tokens",
    get, path = "/api/tokens", tag = "tokens",
    responses((status = 200, description = "API tokens of the space with their creators (admin+, \
        not API tokens)", body = [TokenInfo]))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: UserAdmin,
) -> Result<Json<Vec<TokenInfo>>, AppError> {
    let rows = api_token::Entity::find()
        .filter(api_token::Column::SpaceId.eq(scope.space_id))
        .order_by_desc(api_token::Column::CreatedAt)
        .all(&state.db)
        .await?;
    let ids: Vec<Uuid> = rows.iter().filter_map(|t| t.created_by).collect();
    let creators: HashMap<Uuid, user::Model> = user::Entity::find()
        .filter(user::Column::SpaceId.eq(scope.space_id))
        .filter(user::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    Ok(Json(
        rows.into_iter()
            .map(|t| {
                let creator = t.created_by.and_then(|id| creators.get(&id));
                TokenInfo::new(t, creator)
            })
            .collect(),
    ))
}

#[utoipa::path(
    operation_id = "revoke_token",
    delete, path = "/api/tokens/{id}", tag = "tokens",
    params(("id" = Uuid, Path)),
    responses((status = 204, description = "Revoked (admin+, not API tokens)"))
)]
pub async fn revoke(
    State(state): State<AppState>,
    scope: UserAdmin,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    let res = api_token::Entity::delete_many()
        .filter(api_token::Column::Id.eq(extract::id(&id)?))
        .filter(api_token::Column::SpaceId.eq(scope.space_id))
        .exec(&state.db)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creator(role: Option<Role>, last_login: Option<DateTime<Utc>>) -> user::Model {
        let now = Utc::now();
        user::Model {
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
