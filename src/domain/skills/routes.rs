//! `/api/skills…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::{Skill, SkillInput, SkillSummary, SkillsQuery, service};
use crate::app::AppState;
use crate::domain::paging::{Page, Paged};
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "list_skills",
    get, path = "/api/skills", tag = "skills", params(SkillsQuery),
    responses((status = 200, description = "Skills by slug, without bodies (viewer+)",
        body = Paged<SkillSummary>))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<SkillsQuery>,
) -> Result<Json<Paged<SkillSummary>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    Ok(Json(service::list(&state.db, scope.space_id, page).await?))
}

#[utoipa::path(
    operation_id = "get_skill",
    get, path = "/api/skills/{slug}", tag = "skills", params(("slug" = String, Path)),
    responses((status = 200, description = "The skill with its body (viewer+)", body = Skill))
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
) -> Result<Json<Skill>, AppError> {
    Ok(Json(service::get(&state.db, scope.space_id, &slug).await?))
}

#[utoipa::path(
    operation_id = "upsert_skill",
    put, path = "/api/skills/{slug}", tag = "skills", params(("slug" = String, Path)),
    request_body = SkillInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept) (editor+)",
            body = Skill),
        (status = 201, description = "Created", body = Skill),
        (status = 422, description = "`validation` (`slug`, `name` / `description` / `body` = \
            `required` (a new skill, or `null`) / `too_long`); `too_many_skills` (a new skill \
            beyond 200 per space)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<SkillInput>,
) -> Result<(StatusCode, Json<Skill>), AppError> {
    let (s, created) = service::upsert(&state.db, scope.space_id, &slug, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(s.into())))
}

#[utoipa::path(
    operation_id = "remove_skill",
    delete, path = "/api/skills/{slug}", tag = "skills", params(("slug" = String, Path)),
    responses(
        (status = 204, description = "Deleted (editor+)"),
        (status = 404, description = "No such skill", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}
