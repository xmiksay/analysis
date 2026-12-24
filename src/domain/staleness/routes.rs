//! `/api/work-queue`.

use axum::Json;
use axum::extract::State;

use super::{WorkQueue, service};
use crate::app::AppState;
use crate::error::AppError;
use crate::space::scope::Viewer;

#[utoipa::path(
    operation_id = "work_queue",
    get, path = "/api/work-queue", tag = "work queue",
    responses((status = 200, description = "Stale pages / reviews, untriaged news and series whose last sync \
        failed (viewer+)",
        body = WorkQueue))
)]
pub async fn get_work_queue(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<WorkQueue>, AppError> {
    Ok(Json(service::work_queue(&state.db, scope.space_id).await?))
}
