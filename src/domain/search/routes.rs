//! `/api/search`.

use axum::Json;
use axum::extract::State;

use super::{SearchHit, SearchQuery, service};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::Params;
use crate::space::scope::Viewer;

#[utoipa::path(
    operation_id = "search",
    get, path = "/api/search", tag = "search", params(SearchQuery),
    responses(
        (status = 200, description = "Ranked hits of every kind (viewer+); `total` counts all \
            hits (0 when `offset` is past the end)", body = Paged<SearchHit>),
        (status = 422, description = "`validation` (`q` = `required`, `limit` (1–50), \
            `topic` / `tag` = `unknown`)", body = ErrorBody),
    )
)]
pub async fn get_search(
    State(state): State<AppState>,
    scope: Viewer,
    Params(f): Params<SearchQuery>,
) -> Result<Json<Paged<SearchHit>>, AppError> {
    Ok(Json(service::search(&state.db, scope.space_id, &f).await?))
}
