//! The public share routes on the base host only (any other host: 404,
//! never the SPA): `GET /s/{token}` (the page), `/s/{token}/pdf`,
//! `/s/{token}/img/{sha256}`; every other path under `/s` is a 404 too, on
//! any host. No login; `noindex` everywhere. Traefik rate-limits `/s/` per
//! client IP, so the frozen images are cached a day (privately: a revoke
//! must not outlive a shared cache) and the PDF for a while.

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};

use super::html::{self, Lang, Page};
use super::routes::pdf_response;
use super::service::public::{self, Pdf};
use crate::app::AppState;
use crate::error::AppError;
use crate::host::Site;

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
        .layer(middleware::from_fn_with_state(state, base_only))
}

async fn not_found() -> AppError {
    AppError::NotFound
}

/// 404 on every host but the base host; `noindex` on every answer.
async fn base_only(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let site = crate::auth::request_authority(&req).and_then(|a| state.hosts.classify(&a));
    let mut res = if site == Some(Site::Base) {
        next.run(req).await
    } else {
        AppError::NotFound.into_response()
    };
    res.headers_mut().insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    res
}

fn lang(headers: &HeaderMap) -> Lang {
    Lang::from_accept(
        headers
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|v| v.to_str().ok()),
    )
}

fn html_response(status: StatusCode, body: String) -> Response {
    let mut res = (status, body).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(csp) = HeaderValue::from_str(&html::CSP) {
        h.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// The page of an unknown, revoked or expired link.
fn gone(lang: Lang) -> Response {
    let (title, text) = match lang {
        Lang::Cs => (
            "Odkaz neexistuje",
            "Tento odkaz neexistuje, vypršel nebo byl zrušen.",
        ),
        Lang::En => (
            "Link not found",
            "This link does not exist, has expired or was revoked.",
        ),
    };
    let body = format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\">\
<meta name=\"robots\" content=\"noindex, nofollow\"><title>{title}</title></head>\
<body><h1>{title}</h1><p>{text}</p></body></html>\n"
    );
    html_response(StatusCode::NOT_FOUND, body)
}

async fn page(
    State(state): State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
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
