//! `/api/invitations…` (rules: `service::invitations`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::CurrentUser;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::mail;
use crate::space::SpaceInfo;
use crate::space::repo::invitations::InvitationModel;
use crate::space::role::Role;
use crate::space::scope::UserAdmin;
use crate::space::service::invitations::{self as service, accept_url};

#[derive(Debug, Serialize, ToSchema)]
pub struct InvitationInfo {
    pub id: Uuid,
    pub email: String,
    pub role: Role,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl From<InvitationModel> for InvitationInfo {
    fn from(i: InvitationModel) -> Self {
        Self {
            id: i.id,
            email: i.email,
            role: i.role,
            created_at: i.created_at,
            expires_at: i.expires_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateInvitation {
    pub email: String,
    pub role: Role,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedInvitation {
    pub invitation: InvitationInfo,
    /// The accept link, shown once (also e-mailed when the space has SMTP).
    pub url: String,
}

#[utoipa::path(
    operation_id = "create_invitation",
    post, path = "/api/invitations", tag = "invitations", request_body = CreateInvitation,
    responses(
        (status = 201, description = "Created (admin+, not API tokens; role ≤ your own)", body = CreatedInvitation),
        (status = 403, description = "`forbidden`: role above your own, or an API token", body = ErrorBody),
        (status = 409, description = "`managed_by_idp`: roles come from the IdP", body = ErrorBody),
        (status = 422, description = "`validation` (`email`)", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    scope: UserAdmin,
    Body(body): Body<CreateInvitation>,
) -> Result<(StatusCode, Json<CreatedInvitation>), AppError> {
    let (space, inv, token) = service::create(
        &state.db,
        scope.space_id,
        scope.user_id,
        scope.role,
        &body.email,
        body.role,
    )
    .await?;
    let url = accept_url(&state.hosts, &space.slug, &token);
    mail::send_in_background(
        mail::for_space(&state, &space),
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
    let rows = service::list(&state.db, scope.space_id).await?;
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
    service::revoke(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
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
        (status = 200, description = "Joined the space (its host, logged in there)", body = Accepted),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "Unknown, used or expired invitation, one of another \
            space, or its creator no longer holds its role in the space", body = ErrorBody),
        (status = 409, description = "`managed_by_idp`: roles come from the IdP (the \
            invitation stays pending)", body = ErrorBody),
    )
)]
pub async fn accept(
    State(state): State<AppState>,
    CurrentUser(me): CurrentUser,
    Path(token): Path<String>,
) -> Result<Json<Accepted>, AppError> {
    let (space, role) = service::accept(&state.db, me.space_id, me.id, &token).await?;
    Ok(Json(Accepted {
        url: state.hosts.space_url(&space.slug),
        space: SpaceInfo::from(&space),
        role,
    }))
}
