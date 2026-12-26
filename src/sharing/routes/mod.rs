//! `/api/sharing…`: the trust between spaces — owners only, people only
//! (`UserOwner`: a session; API tokens and so MCP get 403) — but the list of
//! the followed spaces (viewer+, tokens too: the agent's
//! `list_followed_spaces`); `/api/shared/{space}/…` ([`reader`]); the base
//! host's directory `GET /api/directory`.

pub mod reader;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};

use super::{
    DirectoryEntry, FollowView, FollowerView, GrantInput, GrantView, OfferView, PublicSpace,
    SharingInput, service,
};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::host::Site;
use crate::space::SpaceInfo;
use crate::space::scope::{UserOwner, Viewer};

/// A whole list (≤ 100 rows: the caps) as `{items, total}`.
fn all<T>(items: Vec<T>) -> Json<Paged<T>> {
    Json(Paged {
        total: items.len() as u64,
        items,
    })
}

pub fn router() -> Router<AppState> {
    use reader as r;
    Router::new()
        .route("/sharing", put(update))
        .route("/sharing/grants", get(list_grants).post(create_grant))
        .route(
            "/sharing/grants/{reader}",
            axum::routing::delete(revoke_grant),
        )
        .route("/sharing/offers", get(list_offers))
        .route("/sharing/directory", get(list_directory))
        .route("/sharing/followers", get(list_followers))
        .route("/sharing/follows", get(list_follows))
        .route("/sharing/follows/{publisher}", put(follow).delete(unfollow))
        .route("/shared/{space}/topics", get(r::topics))
        .route("/shared/{space}/topics/{slug}", get(r::topic))
        .route(
            "/shared/{space}/topics/{slug}/overview/{page}",
            get(r::page),
        )
        .route("/shared/{space}/analyses", get(r::analyses))
        .route("/shared/{space}/analyses/{slug}", get(r::analysis))
        .route("/shared/{space}/digests", get(r::digests))
        .route("/shared/{space}/digests/{run}", get(r::digest))
        .route("/shared/{space}/news", get(r::news))
        .route("/shared/{space}/news/{id}", get(r::news_item))
        .route("/shared/{space}/figures/{id}/{sha256}", get(r::figure))
        .route("/shared/{space}/media/{key}", get(r::media))
        .route("/directory", get(directory))
}

#[utoipa::path(
    operation_id = "update_sharing",
    put, path = "/api/sharing", tag = "sharing", request_body = SharingInput,
    responses(
        (status = 200, description = "The fields sent changed (owner, people only); back to \
            `private` ends the follows without a grant", body = SpaceInfo),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`description` = `too_long`)", body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    scope: UserOwner,
    Body(body): Body<SharingInput>,
) -> Result<Json<SpaceInfo>, AppError> {
    let s = service::update(&state.db, scope.space_id, body).await?;
    Ok(Json(SpaceInfo::from(&s)))
}

#[utoipa::path(
    operation_id = "list_grants",
    get, path = "/api/sharing/grants", tag = "sharing",
    responses((status = 200, description = "The read grants this space gave, by reader slug \
        (owner, people only)", body = Paged<GrantView>))
)]
pub async fn list_grants(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<Json<Paged<GrantView>>, AppError> {
    Ok(all(service::grants(&state.db, scope.space_id).await?))
}

#[utoipa::path(
    operation_id = "create_grant",
    post, path = "/api/sharing/grants", tag = "sharing", request_body = GrantInput,
    responses(
        (status = 201, description = "Granted read to the reader space (owner, people only)",
            body = GrantView),
        (status = 200, description = "The grant existed", body = GrantView),
        (status = 422, description = "`validation` (`reader` = `unknown` / `self`); \
            `too_many_grants` (100 per space)", body = ErrorBody),
    )
)]
pub async fn create_grant(
    State(state): State<AppState>,
    scope: UserOwner,
    Body(body): Body<GrantInput>,
) -> Result<(StatusCode, Json<GrantView>), AppError> {
    let (view, created) =
        service::grant(&state.db, scope.space_id, &body.reader, scope.user_id).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(view)))
}

#[utoipa::path(
    operation_id = "revoke_grant",
    delete, path = "/api/sharing/grants/{reader}", tag = "sharing",
    params(("reader" = String, Path)),
    responses(
        (status = 204, description = "Revoked; the reader's follow ends with it (owner, people \
            only)"),
        (status = 404, description = "No grant to that space", body = ErrorBody),
    )
)]
pub async fn revoke_grant(
    State(state): State<AppState>,
    scope: UserOwner,
    Path(reader): Path<String>,
) -> Result<StatusCode, AppError> {
    service::revoke(&state.db, scope.space_id, &reader).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "list_offers",
    get, path = "/api/sharing/offers", tag = "sharing",
    responses((status = 200, description = "Grants to this space it does not follow yet \
        (owner, people only)", body = Paged<OfferView>))
)]
pub async fn list_offers(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<Json<Paged<OfferView>>, AppError> {
    Ok(all(service::offers(&state.db, scope.space_id).await?))
}

#[utoipa::path(
    operation_id = "list_directory",
    get, path = "/api/sharing/directory", tag = "sharing",
    responses((status = 200, description = "The public spaces but this one, by name, each with \
        whether this space follows it (owner, people only)", body = Paged<DirectoryEntry>))
)]
pub async fn list_directory(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<Json<Paged<DirectoryEntry>>, AppError> {
    Ok(all(service::directory(&state.db, scope.space_id).await?))
}

#[utoipa::path(
    operation_id = "list_followers",
    get, path = "/api/sharing/followers", tag = "sharing",
    responses((status = 200, description = "Every space that follows this one, granted or \
        public (owner, people only)", body = Paged<FollowerView>))
)]
pub async fn list_followers(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<Json<Paged<FollowerView>>, AppError> {
    Ok(all(service::followers(&state.db, scope.space_id).await?))
}

#[utoipa::path(
    operation_id = "list_follows",
    get, path = "/api/sharing/follows", tag = "sharing",
    responses((status = 200, description = "The spaces this one follows, by slug (viewer+, API \
        tokens too): their slugs open `/api/shared/{space}/…`", body = Paged<FollowView>))
)]
pub async fn list_follows(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<Paged<FollowView>>, AppError> {
    Ok(all(service::follows(&state.db, scope.space_id).await?))
}

#[utoipa::path(
    operation_id = "follow_space",
    put, path = "/api/sharing/follows/{publisher}", tag = "sharing",
    params(("publisher" = String, Path)),
    responses(
        (status = 201, description = "Followed: the publisher granted read or is public \
            (owner, people only)", body = FollowView),
        (status = 200, description = "Already followed", body = FollowView),
        (status = 404, description = "No such space, or it neither granted read nor is public",
            body = ErrorBody),
        (status = 422, description = "`too_many_follows` (100 per space)", body = ErrorBody),
    )
)]
pub async fn follow(
    State(state): State<AppState>,
    scope: UserOwner,
    Path(publisher): Path<String>,
) -> Result<(StatusCode, Json<FollowView>), AppError> {
    let publisher = service::path_slug(&publisher)?;
    let (view, created) =
        service::follow(&state.db, scope.space_id, publisher, scope.user_id).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(view)))
}

#[utoipa::path(
    operation_id = "unfollow_space",
    delete, path = "/api/sharing/follows/{publisher}", tag = "sharing",
    params(("publisher" = String, Path)),
    responses(
        (status = 204, description = "Unfollowed (owner, people only)"),
        (status = 404, description = "Not followed", body = ErrorBody),
    )
)]
pub async fn unfollow(
    State(state): State<AppState>,
    scope: UserOwner,
    Path(publisher): Path<String>,
) -> Result<StatusCode, AppError> {
    let publisher = service::path_slug(&publisher)?;
    service::unfollow(&state.db, scope.space_id, publisher).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "public_directory",
    get, path = "/api/directory", tag = "sharing",
    responses(
        (status = 200, description = "The public spaces, by name (base host only, no login): \
            the landing page's directory", body = Paged<PublicSpace>),
        (status = 404, description = "Any other host", body = ErrorBody),
    )
)]
pub async fn directory(
    State(state): State<AppState>,
    Extension(site): Extension<Site>,
) -> Result<Json<Paged<PublicSpace>>, AppError> {
    if site != Site::Base {
        return Err(AppError::NotFound);
    }
    let base = state.hosts.base_url();
    Ok(all(service::public_spaces(&state.db, &base).await?))
}
