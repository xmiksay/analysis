//! `/api/feed-tokens…` (rules: `service::feed_tokens`; the feeds: `crate::feeds`).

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
use crate::feeds::{self, FeedUrls};
use crate::space::repo::UserModel;
use crate::space::repo::feed_tokens::FeedTokenModel;
use crate::space::scope::UserViewer;
use crate::space::service::feed_tokens as service;

/// The member a feed token belongs to.
#[derive(Debug, Serialize, ToSchema)]
pub struct FeedTokenMember {
    pub id: Uuid,
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FeedTokenInfo {
    pub id: Uuid,
    pub name: String,
    /// Identifies the token in lists (`af_{prefix}_…`).
    pub prefix: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    /// Whose it is (an admin's list shows everyone's).
    pub member: Option<FeedTokenMember>,
    /// The caller's own token.
    pub mine: bool,
}

impl FeedTokenInfo {
    fn new(t: FeedTokenModel, member: Option<UserModel>, me: Uuid) -> Self {
        Self {
            mine: t.user_id == me,
            id: t.id,
            name: t.name,
            prefix: t.prefix,
            created_at: t.created_at,
            last_used_at: t.last_used_at,
            member: member.map(|u| FeedTokenMember {
                id: u.id,
                name: u.name,
                email: u.email,
            }),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateFeedToken {
    /// 1–100 characters.
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedFeedToken {
    pub token: FeedTokenInfo,
    /// The full token, shown only in this response.
    pub secret: String,
    /// The feeds with this token, ready to copy (shown only here too).
    pub urls: FeedUrls,
}

#[utoipa::path(
    operation_id = "create_feed_token",
    post, path = "/api/feed-tokens", tag = "feed-tokens", request_body = CreateFeedToken,
    responses(
        (status = 201, description = "Created: your own (any member, not API tokens)", body = CreatedFeedToken),
        (status = 403, description = "`forbidden`: an API token", body = ErrorBody),
        (status = 422, description = "`validation` (`name`); `too_many_feed_tokens` (20 per member)", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    scope: UserViewer,
    Body(body): Body<CreateFeedToken>,
) -> Result<(StatusCode, Json<CreatedFeedToken>), AppError> {
    let c = service::create(&state.db, scope.space_id, scope.user_id, &body.name).await?;
    let slug = &c.space.slug;
    let urls = feeds::urls(&state.hosts.space_url(slug), slug, &c.secret);
    Ok((
        StatusCode::CREATED,
        Json(CreatedFeedToken {
            token: FeedTokenInfo::new(c.token, Some(c.member), scope.user_id),
            secret: c.secret,
            urls,
        }),
    ))
}

#[utoipa::path(
    operation_id = "list_feed_tokens",
    get, path = "/api/feed-tokens", tag = "feed-tokens",
    responses((status = 200, description = "Your feed tokens; an admin's: all of the space \
        (any member, not API tokens)", body = [FeedTokenInfo]))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: UserViewer,
) -> Result<Json<Vec<FeedTokenInfo>>, AppError> {
    let rows = service::list(&state.db, scope.space_id, scope.user_id, scope.role).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(t, member)| FeedTokenInfo::new(t, member, scope.user_id))
            .collect(),
    ))
}

#[utoipa::path(
    operation_id = "revoke_feed_token",
    delete, path = "/api/feed-tokens/{id}", tag = "feed-tokens",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Revoked: your own, an admin's any (not API tokens)"),
        (status = 404, description = "`not_found`: unknown, or another member's (not an admin)", body = ErrorBody),
    )
)]
pub async fn revoke(
    State(state): State<AppState>,
    scope: UserViewer,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    let id = extract::id(&id)?;
    service::revoke(&state.db, scope.space_id, scope.user_id, scope.role, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
