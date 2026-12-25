//! `GET /api/space/manifest`: the web app manifest of the installable SPA
//! (phase 14 E, `docs/plan/digests.md`). Members only: it carries the space's
//! name, which a private space shows no one else; the SPA links it with
//! `crossorigin="use-credentials"` (a manifest is fetched without cookies otherwise).

use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::space::scope::Viewer;
use crate::space::service;

/// The app's page background (Tailwind `slate-50`, `App.vue`): the splash
/// screen and the toolbar; the SPA's `theme-color` meta tags add the dark one.
const BACKGROUND: &str = "#f8fafc";
/// The Today view (`frontend/src/views/TodayView.vue`).
const START_URL: &str = "/today";

#[derive(Debug, Serialize, ToSchema)]
pub struct ManifestIcon {
    pub src: &'static str,
    pub sizes: &'static str,
    #[serde(rename = "type")]
    pub mime: &'static str,
    pub purpose: &'static str,
}

/// A W3C web app manifest (the fields the SPA's install needs).
#[derive(Debug, Serialize, ToSchema)]
pub struct WebAppManifest {
    /// Stable across `start_url` changes: an installed app stays the same app.
    pub id: &'static str,
    pub name: String,
    pub short_name: String,
    pub start_url: &'static str,
    pub scope: &'static str,
    pub display: &'static str,
    pub background_color: &'static str,
    pub theme_color: &'static str,
    pub icons: [ManifestIcon; 3],
}

impl WebAppManifest {
    fn new(name: String) -> Self {
        let icon = |src, sizes, purpose| ManifestIcon {
            src,
            sizes,
            mime: "image/png",
            purpose,
        };
        Self {
            id: "/",
            short_name: name.clone(),
            name,
            start_url: START_URL,
            scope: "/",
            display: "standalone",
            background_color: BACKGROUND,
            theme_color: BACKGROUND,
            icons: [
                icon("/icons/icon-192.png", "192x192", "any"),
                icon("/icons/icon-512.png", "512x512", "any"),
                icon("/icons/maskable-512.png", "512x512", "maskable"),
            ],
        }
    }
}

#[utoipa::path(
    operation_id = "get_web_app_manifest",
    get, path = "/api/space/manifest", tag = "spaces",
    responses(
        (status = 200, description = "The web app manifest of this space's SPA: its name, \
            `start_url` `/today`, standalone, icons (any member, API tokens too)", body = WebAppManifest,
            content_type = "application/manifest+json"),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
        (status = 404, description = "`not_found`: the base host, no such space or not a member \
            (the space's name is told to members only)", body = ErrorBody),
    )
)]
pub async fn get(State(state): State<AppState>, scope: Viewer) -> Result<Response, AppError> {
    let space = service::load(&state.db, scope.space_id).await?;
    let mut res = Json(WebAppManifest::new(space.name)).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/manifest+json"),
    );
    // Per member (the session decides) and renamed spaces show at the next fetch.
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-cache"),
    );
    Ok(res)
}
