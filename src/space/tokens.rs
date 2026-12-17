//! API tokens (`an_{prefix}_{secret}`): per space, with a role (never owner),
//! valid only as Bearer on their own space's host. Only the digest is stored;
//! the secret is shown once, at creation. Tokens are for content access: they
//! cannot manage tokens, invitations, members or the space (`User*` extractors).

use anyhow::Context as _;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::Actor;
use crate::auth::session::TOUCH_EVERY;
use crate::entity::{api_token, space};
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::space::role::{self, Role};
use crate::space::scope::UserAdmin;
use crate::token;

pub const NAME_MAX: usize = 100;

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

#[derive(Debug, Serialize, ToSchema)]
pub struct TokenInfo {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    /// Identifies the token in lists (`an_{prefix}_…`).
    pub prefix: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl From<api_token::Model> for TokenInfo {
    fn from(t: api_token::Model) -> Self {
        Self {
            id: t.id,
            name: t.name,
            role: t.role,
            prefix: t.prefix,
            created_at: t.created_at,
            last_used_at: t.last_used_at,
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
    Ok((
        StatusCode::CREATED,
        Json(CreatedToken {
            token: t.into(),
            secret,
        }),
    ))
}

#[utoipa::path(
    operation_id = "list_tokens",
    get, path = "/api/tokens", tag = "tokens",
    responses((status = 200, description = "API tokens of the space (admin+, not API tokens)", body = [TokenInfo]))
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
    Ok(Json(rows.into_iter().map(Into::into).collect()))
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
