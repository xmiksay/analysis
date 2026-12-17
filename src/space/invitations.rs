//! Invitations: single-use links (only the digest stored), valid 7 days. The
//! accept page lives on the base host (`/invite/{token}`), so a not-yet member
//! never needs the space host, which does not reveal the space to them.

use anyhow::Context as _;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, Set,
    TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::{BaseHost, CurrentUser};
use crate::entity::{invitation, member, space};
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::host::Hosts;
use crate::mail;
use crate::space::SpaceInfo;
use crate::space::role::{self, Role};
use crate::space::scope::UserAdmin;
use crate::token;

pub const TTL: TimeDelta = TimeDelta::days(7);

#[derive(Debug, Serialize, ToSchema)]
pub struct InvitationInfo {
    pub id: Uuid,
    pub email: String,
    pub role: Role,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl From<invitation::Model> for InvitationInfo {
    fn from(i: invitation::Model) -> Self {
        Self {
            id: i.id,
            email: i.email,
            role: i.role,
            created_at: i.created_at,
            expires_at: i.expires_at,
        }
    }
}

/// The accept page's URL for `token`.
pub fn accept_url(hosts: &Hosts, token: &str) -> String {
    format!("{}/invite/{token}", hosts.base_url())
}

/// Inserts an invitation; returns it with its secret token (never stored).
pub async fn insert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    email: String,
    role: Role,
    created_by: Option<Uuid>,
) -> anyhow::Result<(invitation::Model, String)> {
    let token = token::random()?;
    let now = Utc::now();
    let model = invitation::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(space_id),
        email: Set(email),
        role: Set(role),
        token_digest: Set(token::digest(&token)),
        created_by: Set(created_by),
        created_at: Set(now),
        expires_at: Set(now + TTL),
    }
    .insert(db)
    .await
    .context("insert invitation")?;
    Ok((model, token))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateInvitation {
    pub email: String,
    pub role: Role,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedInvitation {
    pub invitation: InvitationInfo,
    /// The accept link, shown once (also e-mailed when SMTP is configured).
    pub url: String,
}

#[utoipa::path(
    operation_id = "create_invitation",
    post, path = "/api/invitations", tag = "invitations", request_body = CreateInvitation,
    responses(
        (status = 201, description = "Created (admin+, not API tokens; role ≤ your own)", body = CreatedInvitation),
        (status = 403, description = "`forbidden`: role above your own, or an API token", body = ErrorBody),
        (status = 422, description = "`validation` (`email`)", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    scope: UserAdmin,
    Body(body): Body<CreateInvitation>,
) -> Result<(StatusCode, Json<CreatedInvitation>), AppError> {
    let email = extract::email(&body.email)?;
    role::check_invite(scope.role, body.role)?;
    let space = space::Entity::find_by_id(scope.space_id)
        .one(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let (inv, token) = insert(&state.db, space.id, email, body.role, Some(scope.user_id)).await?;
    let url = accept_url(&state.hosts, &token);
    mail::send_in_background(
        state.mailer.clone(),
        mail::invitation(&inv.email, &space.name, inv.role, &url),
    );
    Ok((
        StatusCode::CREATED,
        Json(CreatedInvitation {
            invitation: inv.into(),
            url,
        }),
    ))
}

#[utoipa::path(
    operation_id = "list_invitations",
    get, path = "/api/invitations", tag = "invitations",
    responses((status = 200, description = "Pending invitations (admin+, not API tokens)", body = [InvitationInfo]))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: UserAdmin,
) -> Result<Json<Vec<InvitationInfo>>, AppError> {
    let rows = invitation::Entity::find()
        .filter(invitation::Column::SpaceId.eq(scope.space_id))
        .filter(invitation::Column::ExpiresAt.gt(Utc::now()))
        .order_by_desc(invitation::Column::CreatedAt)
        .all(&state.db)
        .await?;
    Ok(Json(rows.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    operation_id = "revoke_invitation",
    delete, path = "/api/invitations/{id}", tag = "invitations",
    params(("id" = Uuid, Path)),
    responses((status = 204, description = "Revoked (admin+, not API tokens)"))
)]
pub async fn revoke(
    State(state): State<AppState>,
    scope: UserAdmin,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    let res = invitation::Entity::delete_many()
        .filter(invitation::Column::Id.eq(extract::id(&id)?))
        .filter(invitation::Column::SpaceId.eq(scope.space_id))
        .exec(&state.db)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The inviter must still be a member with at least the invitation's role, so a
/// demoted or removed member's invitation cannot restore their old role. The
/// CLI's invitations (`created_by` NULL) are the instance admin's and stay valid.
async fn creator_still_entitled(
    db: &impl ConnectionTrait,
    inv: &invitation::Model,
) -> Result<bool, AppError> {
    let Some(creator) = inv.created_by else {
        return Ok(true);
    };
    let m = member::Entity::find_by_id((inv.space_id, creator))
        .one(db)
        .await?;
    Ok(m.is_some_and(|m| m.role >= inv.role))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Accepted {
    pub space: SpaceInfo,
    /// The caller's role now (an existing member keeps the higher role).
    pub role: Role,
    pub url: String,
}

#[utoipa::path(
    operation_id = "accept_invitation",
    post, path = "/api/invitations/{token}/accept", tag = "invitations",
    params(("token" = String, Path)),
    responses(
        (status = 200, description = "Joined the space (base host, logged in)", body = Accepted),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "Unknown, used or expired invitation, or its creator no \
            longer holds its role in the space", body = ErrorBody),
    )
)]
pub async fn accept(
    _: BaseHost,
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(token): Path<String>,
) -> Result<Json<Accepted>, AppError> {
    let txn = state.db.begin().await?;
    // Deleting it is what makes the link single-use, also under concurrent accepts.
    let inv = invitation::Entity::delete_many()
        .filter(invitation::Column::TokenDigest.eq(token::digest(&token)))
        .filter(invitation::Column::ExpiresAt.gt(Utc::now()))
        .exec_with_returning(&txn)
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::NotFound)?;
    if !creator_still_entitled(&txn, &inv).await? {
        // Stays consumed: it could only come back to life if its creator regained the role.
        txn.commit().await?;
        return Err(AppError::NotFound);
    }
    let space = space::Entity::find_by_id(inv.space_id)
        .one(&txn)
        .await?
        .ok_or(AppError::NotFound)?;
    let existing = member::Entity::find_by_id((space.id, user.id))
        .one(&txn)
        .await?;
    let role = match existing {
        Some(m) if m.role >= inv.role => m.role,
        Some(m) => {
            let mut active: member::ActiveModel = m.into();
            active.role = Set(inv.role);
            active.update(&txn).await?.role
        }
        None => {
            member::ActiveModel {
                space_id: Set(space.id),
                user_id: Set(user.id),
                role: Set(inv.role),
                created_at: Set(Utc::now()),
            }
            .insert(&txn)
            .await?
            .role
        }
    };
    txn.commit().await?;
    tracing::info!(space = %space.slug, user = %user.id, role = role.as_str(), "invitation accepted");
    Ok(Json(Accepted {
        url: state.hosts.space_url(&space.slug),
        space: SpaceInfo::from(&space),
        role,
    }))
}
