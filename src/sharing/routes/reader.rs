//! `/api/shared/{space}/…`: a followed space's topics, overview pages,
//! analyses, digests and (while it shares them) news, read-only, for any member of the reader space
//! (viewer+, API tokens too). The space comes only from the caller's
//! [`ReadScope`]: one it does not follow (or unknown, or its own) is a 404.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use uuid::Uuid;

use crate::app::AppState;
use crate::domain::digests::DigestsQuery;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::Params;
use crate::sharing::read::{self, Style, media};
use crate::sharing::scope::{Publisher, ReadScope};
use crate::sharing::service::path_slug;
use crate::sharing::views::{
    SharedAnalysesQuery, SharedAnalysis, SharedAnalysisItem, SharedDigest, SharedDigestItem,
    SharedNewsDetail, SharedNewsItem, SharedNewsQuery, SharedPage, SharedTopicDetail, SharedTopics,
};
use crate::space::scope::Viewer;

/// Images of a shared text: browsers only; a follow may end.
const CACHE_IMAGE: &str = "private, max-age=3600";

/// The caller's read scope and the followed publisher `space` of it.
pub async fn scoped(
    state: &AppState,
    scope: &Viewer,
    space: &str,
) -> Result<(ReadScope, Publisher), AppError> {
    let slug = path_slug(space)?;
    let rs = ReadScope::load(&state.db, scope.space_id).await?;
    let p = rs.publisher(slug)?.clone();
    Ok((rs, p))
}

#[utoipa::path(
    operation_id = "list_shared_topics",
    get, path = "/api/shared/{space}/topics", tag = "shared", params(("space" = String, Path)),
    responses(
        (status = 200, description = "A followed space's topic tree, flat (viewer+)",
            body = SharedTopics),
        (status = 404, description = "Not a followed space", body = ErrorBody),
    )
)]
pub async fn topics(
    State(state): State<AppState>,
    scope: Viewer,
    Path(space): Path<String>,
) -> Result<Json<SharedTopics>, AppError> {
    let (_, p) = scoped(&state, &scope, &space).await?;
    Ok(Json(read::topics(&state.db, &p).await?))
}

#[utoipa::path(
    operation_id = "get_shared_topic",
    get, path = "/api/shared/{space}/topics/{slug}", tag = "shared",
    params(("space" = String, Path), ("slug" = String, Path)),
    responses(
        (status = 200, description = "A topic of a followed space: description, subtopics, \
            overview page summaries (viewer+)", body = SharedTopicDetail),
        (status = 404, description = "Not a followed space, or no such topic", body = ErrorBody),
    )
)]
pub async fn topic(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, slug)): Path<(String, String)>,
) -> Result<Json<SharedTopicDetail>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::topic(&state.db, &p, &style, &slug).await?))
}

#[utoipa::path(
    operation_id = "get_shared_page",
    get, path = "/api/shared/{space}/topics/{slug}/overview/{page}", tag = "shared",
    params(("space" = String, Path), ("slug" = String, Path), ("page" = String, Path)),
    responses(
        (status = 200, description = "An overview page of a followed space (viewer+)",
            body = SharedPage),
        (status = 404, description = "Not a followed space, or no such page", body = ErrorBody),
    )
)]
pub async fn page(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, slug, page)): Path<(String, String, String)>,
) -> Result<Json<SharedPage>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::page(&state.db, &p, &style, &slug, &page).await?))
}

#[utoipa::path(
    operation_id = "list_shared_analyses",
    get, path = "/api/shared/{space}/analyses", tag = "shared",
    params(("space" = String, Path), SharedAnalysesQuery),
    responses(
        (status = 200, description = "A followed space's analyses that are not retracted, \
            newest update first (viewer+)", body = Paged<SharedAnalysisItem>),
        (status = 404, description = "Not a followed space", body = ErrorBody),
        (status = 422, description = "`validation` (`topic` = `unknown`, `limit`)",
            body = ErrorBody),
    )
)]
pub async fn analyses(
    State(state): State<AppState>,
    scope: Viewer,
    Path(space): Path<String>,
    Params(q): Params<SharedAnalysesQuery>,
) -> Result<Json<Paged<SharedAnalysisItem>>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::analyses(&state.db, &p, &style, &q).await?))
}

#[utoipa::path(
    operation_id = "get_shared_analysis",
    get, path = "/api/shared/{space}/analyses/{slug}", tag = "shared",
    params(("space" = String, Path), ("slug" = String, Path)),
    responses(
        (status = 200, description = "An analysis of a followed space (viewer+); a retracted \
            one is not shared", body = SharedAnalysis),
        (status = 404, description = "Not a followed space, or no such shared analysis",
            body = ErrorBody),
    )
)]
pub async fn analysis(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, slug)): Path<(String, String)>,
) -> Result<Json<SharedAnalysis>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::analysis(&state.db, &p, &style, &slug).await?))
}

#[utoipa::path(
    operation_id = "list_shared_digests",
    get, path = "/api/shared/{space}/digests", tag = "shared",
    params(("space" = String, Path), DigestsQuery),
    responses(
        (status = 200, description = "A followed space's digests, newest run first, without \
            bodies (viewer+)", body = Paged<SharedDigestItem>),
        (status = 404, description = "Not a followed space", body = ErrorBody),
        (status = 422, description = "`validation` (`limit`)", body = ErrorBody),
    )
)]
pub async fn digests(
    State(state): State<AppState>,
    scope: Viewer,
    Path(space): Path<String>,
    Params(q): Params<DigestsQuery>,
) -> Result<Json<Paged<SharedDigestItem>>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::digests(&state.db, &p, &style, &q).await?))
}

#[utoipa::path(
    operation_id = "get_shared_digest",
    get, path = "/api/shared/{space}/digests/{run}", tag = "shared",
    params(("space" = String, Path), ("run" = String, Path)),
    responses(
        (status = 200, description = "A digest of a followed space: its links to shared records, \
            the frozen markets table (viewer+)", body = SharedDigest),
        (status = 404, description = "Not a followed space, or no such digest", body = ErrorBody),
    )
)]
pub async fn digest(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, run)): Path<(String, String)>,
) -> Result<Json<SharedDigest>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::digest(&state.db, &p, &style, &run).await?))
}

#[utoipa::path(
    operation_id = "list_shared_news",
    get, path = "/api/shared/{space}/news", tag = "shared",
    params(("space" = String, Path), SharedNewsQuery),
    responses(
        (status = 200, description = "A followed space's `triaged` / `analyzed` news while it \
            shares them: metadata and the original link, newest published first (viewer+)",
            body = Paged<SharedNewsItem>),
        (status = 404, description = "Not a followed space, or it does not share news",
            body = ErrorBody),
        (status = 422, description = "`validation` (`topic` = `unknown`, `limit`)",
            body = ErrorBody),
    )
)]
pub async fn news(
    State(state): State<AppState>,
    scope: Viewer,
    Path(space): Path<String>,
    Params(q): Params<SharedNewsQuery>,
) -> Result<Json<Paged<SharedNewsItem>>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    Ok(Json(read::news(&state.db, &p, &style, &q).await?))
}

#[utoipa::path(
    operation_id = "get_shared_news",
    get, path = "/api/shared/{space}/news/{id}", tag = "shared",
    params(("space" = String, Path), ("id" = Uuid, Path)),
    responses(
        (status = 200, description = "A shared news item of a followed space (viewer+)",
            body = SharedNewsDetail),
        (status = 404, description = "Not a followed space, it does not share news, or no \
            such shared item", body = ErrorBody),
    )
)]
pub async fn news_item(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, id)): Path<(String, String)>,
) -> Result<Json<SharedNewsDetail>, AppError> {
    let (rs, p) = scoped(&state, &scope, &space).await?;
    let style = Style::Reader(&rs);
    let id = crate::extract::id(&id)?;
    Ok(Json(read::news_item(&state.db, &p, &style, id).await?))
}

fn image(content_type: &'static str, bytes: bytes::Bytes) -> Response {
    let headers = [
        (header::CONTENT_TYPE, content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, crate::media::routes::CSP),
        (header::CACHE_CONTROL, CACHE_IMAGE),
    ];
    (headers, bytes).into_response()
}

#[utoipa::path(
    operation_id = "get_shared_figure",
    get, path = "/api/shared/{space}/figures/{id}/{sha256}", tag = "shared",
    params(("space" = String, Path), ("id" = String, Path), ("sha256" = String, Path)),
    responses(
        (status = 200, description = "A figure of the followed space's attachment that one of \
            its shared texts shows (viewer+)", content_type = "image/*", body = String),
        (status = 404, description = "Not a followed space, or no shared text shows it",
            body = ErrorBody),
    )
)]
pub async fn figure(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, id, sha256)): Path<(String, String, String)>,
) -> Result<Response, AppError> {
    let (_, p) = scoped(&state, &scope, &space).await?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::NotFound)?;
    let (bytes, t) = media::figure(&state.db, state.storage.as_ref(), &p, id, &sha256).await?;
    Ok(image(t, bytes))
}

#[utoipa::path(
    operation_id = "get_shared_media",
    get, path = "/api/shared/{space}/media/{key}", tag = "shared",
    params(("space" = String, Path), ("key" = String, Path)),
    responses(
        (status = 200, description = "An article image of the followed space that one of its \
            shared texts shows (viewer+)", content_type = "image/*", body = String),
        (status = 404, description = "Not a followed space, or no shared text shows it",
            body = ErrorBody),
        (status = 502, description = "`media_unavailable`", body = ErrorBody),
    )
)]
pub async fn media(
    State(state): State<AppState>,
    scope: Viewer,
    Path((space, key)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let (_, p) = scoped(&state, &scope, &space).await?;
    let i = media::image(
        &state.db,
        &state.fetcher,
        &state.media_slots,
        state.storage.as_ref(),
        &p,
        &key,
    )
    .await?;
    Ok(image(i.content_type, i.bytes))
}
