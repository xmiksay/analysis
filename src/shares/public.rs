//! The public share routes on the base host only (any other host: 404,
//! never the SPA): `GET /s/{token}` (the page), `/s/{token}/pdf`,
//! `/s/{token}/img/{sha256}`; every other path under `/s` is a 404 too, on
//! any host. No login; `noindex` everywhere. Traefik rate-limits `/s/` per
//! client IP, so the frozen images are cached a day (privately: a revoke
//! must not outlive a shared cache) and the PDF for a while.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};

use super::html::{self, Page};
use super::routes::pdf_response;
use super::service::public::{self, Pdf};
use crate::app::AppState;
use crate::error::AppError;
use crate::public_html::{self as kit, Label, Lang};

/// A frozen image never changes under its SHA-256, but a revoke must take
/// effect: browsers only, for a day.
const CACHE_IMAGE: &str = "private, max-age=86400";
/// The PDF changes only with a refresh.
const CACHE_PDF: &str = "private, max-age=300";

pub fn router(state: AppState) -> Router<AppState> {
    let s = Router::new()
        .route("/{token}", get(page))
        .route("/{token}/pdf", get(pdf))
        .route("/{token}/img/{sha256}", get(image))
        // Never the SPA under `/s` (`/s/x/`, `/s/x/y/z`; `/s/` below: a
        // nested router does not see it).
        .fallback(not_found);
    Router::new()
        .route("/s/", any(not_found))
        .nest("/s", s)
        .layer(middleware::from_fn_with_state(state, kit::base_only))
        .layer(middleware::map_response(kit::noindex))
}

async fn not_found() -> AppError {
    AppError::NotFound
}

fn html_response(status: StatusCode, body: String) -> Response {
    kit::html_response(status, body, &html::CSP, "no-store")
}

/// The page of an unknown, revoked or expired link.
fn gone(lang: Lang) -> Response {
    let body = kit::not_found_page(lang.label(Label::LinkGone), lang.label(Label::LinkGoneText));
    html_response(StatusCode::NOT_FOUND, body)
}

async fn page(
    State(state): State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = Lang::from_headers(&headers);
    let s = match public::open(&state.db, &token).await {
        Ok(s) => s,
        Err(AppError::NotFound) => return Ok(gone(lang)),
        Err(e) => return Err(e),
    };
    let body = html::render(
        &Page {
            token: &s.token,
            kind: s.kind,
            title: &s.title,
            markdown: &s.markdown,
            source_url: s.source_url.as_deref(),
            snapshot_at: s.snapshot_at,
            pdf: state.pdf.is_some(),
        },
        lang,
    );
    Ok(html_response(StatusCode::OK, body))
}

async fn pdf(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<Response, AppError> {
    let s = public::open(&state.db, &token).await?;
    let p = Pdf {
        db: &state.db,
        storage: state.storage.as_ref(),
        renderer: state.pdf.as_ref(),
        failures: &state.share_pdf_failures,
    };
    let bytes = public::pdf(p, &s).await?;
    Ok(pdf_response(&s.title, bytes, CACHE_PDF))
}

async fn image(
    State(state): State<AppState>,
    Path((token, sha256)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let s = public::peek(&state.db, &token).await?;
    let (bytes, content_type) =
        public::image(&state.db, state.storage.as_ref(), &s, &sha256).await?;
    let headers = [
        (header::CONTENT_TYPE, content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, crate::media::routes::CSP),
        (header::CACHE_CONTROL, CACHE_IMAGE),
        (header::CONTENT_DISPOSITION, "inline"),
    ];
    Ok((headers, bytes).into_response())
}
