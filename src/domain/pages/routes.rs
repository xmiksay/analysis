//! `/api/topics/{slug}/overview/{page}…` and `/api/topics/{slug}/review…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::IntoParams;

use super::{
    PageInput, PageView, ReviewInput, Target, VersionSummary, VersionView, Write, service,
};
use crate::app::AppState;
use crate::domain::paging::{Page, Paged};
use crate::domain::tags::Saved;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body, Params};
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct VersionsQuery {
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

async fn upsert(
    state: &AppState,
    scope: &Editor,
    topic: &str,
    target: Target,
    w: Write,
) -> Result<(StatusCode, Json<Saved<PageView>>), AppError> {
    let (item, created, warnings) = service::write(&state.db, scope, topic, target, w).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(Saved { item, warnings })))
}

async fn show(
    state: &AppState,
    scope: &Viewer,
    topic: &str,
    target: Target,
) -> Result<Json<PageView>, AppError> {
    let (t, p) = service::get(&state.db, scope.space_id, topic, &target).await?;
    Ok(Json(service::view(&state.db, &t, p).await?))
}

async fn list_versions(
    state: &AppState,
    scope: &Viewer,
    topic: &str,
    target: Target,
    q: VersionsQuery,
) -> Result<Json<Paged<VersionSummary>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    let (_, p) = service::get(&state.db, scope.space_id, topic, &target).await?;
    Ok(Json(service::versions(&state.db, &p, page).await?))
}

async fn show_version(
    state: &AppState,
    scope: &Viewer,
    topic: &str,
    target: Target,
    id: &str,
) -> Result<Json<VersionView>, AppError> {
    let id = extract::id(id)?;
    let (_, p) = service::get(&state.db, scope.space_id, topic, &target).await?;
    Ok(Json(service::version(&state.db, &p, id).await?))
}

#[utoipa::path(
    operation_id = "upsert_overview_page",
    put, path = "/api/topics/{slug}/overview/{page}", tag = "overview",
    params(("slug" = String, Path), ("page" = String, Path)), request_body = PageInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept): a new version \
            when summary or body changed; `warnings` names each dropped unknown tag and each \
            internal link that does not resolve (`link_unknown`) (editor+)",
            body = Saved<PageView>),
        (status = 201, description = "Created with its first version", body = Saved<PageView>),
        (status = 422, description = "`validation` (`slug`, `title` / `body` (`required` for a \
            new page), `summary`, `tags` = `too_many`); `too_many_overview_pages` (a new page \
            beyond 100 per topic)", body = ErrorBody),
    )
)]
pub async fn put_page(
    State(state): State<AppState>,
    scope: Editor,
    Path((topic, slug)): Path<(String, String)>,
    Body(body): Body<PageInput>,
) -> Result<(StatusCode, Json<Saved<PageView>>), AppError> {
    upsert(
        &state,
        &scope,
        &topic,
        Target::Page(slug),
        Write::from(body),
    )
    .await
}

#[utoipa::path(
    operation_id = "get_overview_page",
    get, path = "/api/topics/{slug}/overview/{page}", tag = "overview",
    params(("slug" = String, Path), ("page" = String, Path)),
    responses((status = 200, description = "Current version + staleness (viewer+)", body = PageView))
)]
pub async fn get_page(
    State(state): State<AppState>,
    scope: Viewer,
    Path((topic, slug)): Path<(String, String)>,
) -> Result<Json<PageView>, AppError> {
    show(&state, &scope, &topic, Target::Page(slug)).await
}

#[utoipa::path(
    operation_id = "remove_overview_page",
    delete, path = "/api/topics/{slug}/overview/{page}", tag = "overview",
    params(("slug" = String, Path), ("page" = String, Path)),
    responses((status = 204, description = "Deleted with its versions (editor+)"))
)]
pub async fn delete_page(
    State(state): State<AppState>,
    scope: Editor,
    Path((topic, slug)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &topic, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "list_overview_page_versions",
    get, path = "/api/topics/{slug}/overview/{page}/versions", tag = "overview",
    params(("slug" = String, Path), ("page" = String, Path), VersionsQuery),
    responses((status = 200, description = "Versions, newest first, without bodies (viewer+)",
        body = Paged<VersionSummary>))
)]
pub async fn page_versions(
    State(state): State<AppState>,
    scope: Viewer,
    Path((topic, slug)): Path<(String, String)>,
    Params(q): Params<VersionsQuery>,
) -> Result<Json<Paged<VersionSummary>>, AppError> {
    list_versions(&state, &scope, &topic, Target::Page(slug), q).await
}

#[utoipa::path(
    operation_id = "get_overview_page_version",
    get, path = "/api/topics/{slug}/overview/{page}/versions/{id}", tag = "overview",
    params(("slug" = String, Path), ("page" = String, Path), ("id" = Uuid, Path)),
    responses((status = 200, description = "One version (viewer+)", body = VersionView))
)]
pub async fn page_version(
    State(state): State<AppState>,
    scope: Viewer,
    Path((topic, slug, id)): Path<(String, String, String)>,
) -> Result<Json<VersionView>, AppError> {
    show_version(&state, &scope, &topic, Target::Page(slug), &id).await
}

#[utoipa::path(
    operation_id = "upsert_review",
    put, path = "/api/topics/{slug}/review", tag = "review",
    params(("slug" = String, Path)), request_body = ReviewInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept): a new version \
            when summary or body changed; `warnings` names each dropped unknown tag and each \
            internal link that does not resolve (`link_unknown`) (editor+)",
            body = Saved<PageView>),
        (status = 201, description = "Created with its first version", body = Saved<PageView>),
        (status = 422, description = "`validation` (`summary`, `body` (`required` for the \
            first write), `tags` = `too_many`)", body = ErrorBody),
    )
)]
pub async fn put_review(
    State(state): State<AppState>,
    scope: Editor,
    Path(topic): Path<String>,
    Body(body): Body<ReviewInput>,
) -> Result<(StatusCode, Json<Saved<PageView>>), AppError> {
    upsert(&state, &scope, &topic, Target::Review, Write::from(body)).await
}

#[utoipa::path(
    operation_id = "get_review",
    get, path = "/api/topics/{slug}/review", tag = "review",
    params(("slug" = String, Path)),
    responses((status = 200, description = "Current version + staleness; 404 before the first \
        write (viewer+)", body = PageView))
)]
pub async fn get_review(
    State(state): State<AppState>,
    scope: Viewer,
    Path(topic): Path<String>,
) -> Result<Json<PageView>, AppError> {
    show(&state, &scope, &topic, Target::Review).await
}

#[utoipa::path(
    operation_id = "list_review_versions",
    get, path = "/api/topics/{slug}/review/versions", tag = "review",
    params(("slug" = String, Path), VersionsQuery),
    responses((status = 200, description = "Versions, newest first, without bodies (viewer+)",
        body = Paged<VersionSummary>))
)]
pub async fn review_versions(
    State(state): State<AppState>,
    scope: Viewer,
    Path(topic): Path<String>,
    Params(q): Params<VersionsQuery>,
) -> Result<Json<Paged<VersionSummary>>, AppError> {
    list_versions(&state, &scope, &topic, Target::Review, q).await
}

#[utoipa::path(
    operation_id = "get_review_version",
    get, path = "/api/topics/{slug}/review/versions/{id}", tag = "review",
    params(("slug" = String, Path), ("id" = Uuid, Path)),
    responses((status = 200, description = "One version (viewer+)", body = VersionView))
)]
pub async fn review_version(
    State(state): State<AppState>,
    scope: Viewer,
    Path((topic, id)): Path<(String, String)>,
) -> Result<Json<VersionView>, AppError> {
    show_version(&state, &scope, &topic, Target::Review, &id).await
}

async fn restore(
    state: &AppState,
    scope: &Editor,
    topic: &str,
    target: Target,
    id: &str,
) -> Result<Json<Saved<PageView>>, AppError> {
    let id = extract::id(id)?;
    let (item, warnings) = service::restore(&state.db, scope, topic, target, id).await?;
    Ok(Json(Saved { item, warnings }))
}

#[utoipa::path(
    operation_id = "restore_overview_page_version",
    post, path = "/api/topics/{slug}/overview/{page}/versions/{id}/restore", tag = "overview",
    params(("slug" = String, Path), ("page" = String, Path), ("id" = Uuid, Path)),
    responses(
        (status = 200, description = "The version's summary and body written as the current \
            text: a new version by the caller, none when it is the current text; title, \
            position and tags kept; `warnings` as for the upsert (editor+)",
            body = Saved<PageView>),
        (status = 404, description = "No such page or version", body = ErrorBody),
    )
)]
pub async fn restore_page_version(
    State(state): State<AppState>,
    scope: Editor,
    Path((topic, slug, id)): Path<(String, String, String)>,
) -> Result<Json<Saved<PageView>>, AppError> {
    restore(&state, &scope, &topic, Target::Page(slug), &id).await
}

#[utoipa::path(
    operation_id = "restore_review_version",
    post, path = "/api/topics/{slug}/review/versions/{id}/restore", tag = "review",
    params(("slug" = String, Path), ("id" = Uuid, Path)),
    responses(
        (status = 200, description = "As for an overview page: the version's text as the \
            current one (editor+)", body = Saved<PageView>),
        (status = 404, description = "No review or no such version", body = ErrorBody),
    )
)]
pub async fn restore_review_version(
    State(state): State<AppState>,
    scope: Editor,
    Path((topic, id)): Path<(String, String)>,
) -> Result<Json<Saved<PageView>>, AppError> {
    restore(&state, &scope, &topic, Target::Review, &id).await
}
