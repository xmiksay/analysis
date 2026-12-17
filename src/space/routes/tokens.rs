//! `/api/tokens…` (rules: `service::tokens`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::space::repo::UserModel;
use crate::space::repo::tokens::TokenModel;
use crate::space::role::Role;
use crate::space::scope::UserAdmin;
use crate::space::service::tokens as service;

/// Who created a token (in `idp` mode the token lives on their role and logins).
#[derive(Debug, Serialize, ToSchema)]
pub struct TokenCreator {
    pub id: Uuid,
    pub name: Option<String>,
    pub email: Option<String>,
    pub last_login_at: Option<DateTime<Utc>>,
}

impl From<UserModel> for TokenCreator {
    fn from(u: UserModel) -> Self {
        Self {
            id: u.id,
            name: u.name,
            email: u.email,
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
    fn new(t: TokenModel, creator: Option<UserModel>) -> Self {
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
    let (t, me, secret) = service::create(
        &state.db,
        scope.space_id,
        scope.user_id,
        scope.role,
        &body.name,
        body.role,
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedToken {
            token: TokenInfo::new(t, me),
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
    let rows = service::list(&state.db, scope.space_id).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(t, creator)| TokenInfo::new(t, creator))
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
    service::revoke(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
