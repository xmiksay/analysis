//! Probes: liveness (`/api/live`, process only) and readiness (`/api/health`,
//! database ping). Liveness must not touch the database: a DB outage would
//! otherwise make k8s restart every healthy pod. The ping: [`repo`].

mod repo;

use anyhow::Context;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::error::{AppError, ErrorBody};

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    /// Always `ok` (any failure is a 503 error body).
    pub status: HealthStatus,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
}

#[utoipa::path(
    get,
    path = "/api/live",
    tag = "health",
    responses((status = 200, description = "The process serves requests", body = HealthResponse))
)]
pub async fn live() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: HealthStatus::Ok,
    })
}

#[utoipa::path(
    get,
    path = "/api/health",
    tag = "health",
    responses(
        (status = 200, description = "Service and database are up", body = HealthResponse),
        (status = 503, description = "Database unreachable (`unavailable`)", body = ErrorBody),
    )
)]
pub async fn health(State(state): State<AppState>) -> Result<Json<HealthResponse>, AppError> {
    repo::ping(&state.db)
        .await
        .context("health check: database ping")
        .map_err(AppError::Unavailable)?;
    Ok(Json(HealthResponse {
        status: HealthStatus::Ok,
    }))
}
