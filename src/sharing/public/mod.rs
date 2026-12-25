//! The public pages of public spaces on the base host only (any other host: a
//! JSON 404, never the SPA), server-rendered like the shares (`/s/`):
//! `/p/{space}/` (topic tree, latest analyses), `/p/{space}/topics/{slug}`,
//! `…/overview/{page}`, `/p/{space}/analyses/{slug}` (active and superseded;
//! retracted: 404), `/p/{space}/digests…` ([`digests`]),
//! `/p/{space}/sitemap.xml` (indexable spaces only). Charts
//! and diagrams are images drawn on request (`…/blocks/{n}`, through the
//! renderer's cache), attachment figures and article images only those a
//! shared text shows. A private or unknown space: 404. Traefik rate-limits
//! `/p/` like `/s/`.

pub(crate) mod digests;
pub mod html;

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{any, get};
use uuid::Uuid;

use self::html::Site;
use crate::app::AppState;
use crate::error::AppError;
use crate::host::Site as HostSite;
use crate::render::RenderKind;
use crate::render::fences;
use crate::shares::html::Lang;
use crate::shares::service::origin::analysis_text;
use crate::sharing::read::{self, Style, media};
use crate::sharing::scope::{self, Publisher};
use crate::sharing::views::SharedAnalysesQuery;

/// Pages and drawings: short, so a space turning private ends soon.
const CACHE_PAGE: &str = "public, max-age=60";
/// Images of a shared text.
const CACHE_IMAGE: &str = "public, max-age=300";
/// Analyses on the index page.
const LATEST: u64 = 20;
/// Analyses on a topic page.
const TOPIC_ANALYSES: u64 = 50;

pub fn router(state: AppState) -> Router<AppState> {
    let p = Router::new()
        .route("/{space}", get(slash))
        .route("/{space}/", get(index))
        .route("/{space}/sitemap.xml", get(sitemap))
        .route("/{space}/topics/{slug}", get(topic))
        .route("/{space}/topics/{slug}/blocks/{n}", get(topic_block))
        .route("/{space}/topics/{slug}/overview/{page}", get(page))
        .route(
            "/{space}/topics/{slug}/overview/{page}/blocks/{n}",
            get(page_block),
        )
        .route("/{space}/analyses/{slug}", get(analysis))
        .route("/{space}/analyses/{slug}/blocks/{n}", get(analysis_block))
        .route("/{space}/digests", get(digests::list))
        .route("/{space}/digests/{run}", get(digests::digest))
        .route("/{space}/digests/{run}/blocks/{n}", get(digests::block))
        .route("/{space}/figures/{id}/{sha256}", get(figure))
        .route("/{space}/media/{key}", get(image))
        .fallback(not_found);
    Router::new()
        .route("/p", any(not_found))
        .route("/p/", any(not_found))
        .nest("/p", p)
        .layer(middleware::from_fn_with_state(state, base_only))
}

/// 404 (JSON) on every host but the base host.
async fn base_only(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let site = crate::auth::request_authority(&req).and_then(|a| state.hosts.classify(&a));
    if site == Some(HostSite::Base) {
        next.run(req).await
    } else {
        AppError::NotFound.into_response()
    }
}

async fn not_found(headers: HeaderMap) -> Response {
    gone(lang(&headers))
}

fn lang(headers: &HeaderMap) -> Lang {
    Lang::from_accept(
        headers
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|v| v.to_str().ok()),
    )
}

fn robots(res: &mut Response, indexable: bool) {
    let v = if indexable {
        "index, follow"
    } else {
        "noindex, nofollow"
    };
    res.headers_mut()
        .insert("x-robots-tag", HeaderValue::from_static(v));
}

fn html_response(body: String, indexable: bool) -> Response {
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(csp) = HeaderValue::from_str(&html::CSP) {
        h.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(CACHE_PAGE));
    // The labels follow `Accept-Language`: a shared cache keys on it.
    h.insert(header::VARY, HeaderValue::from_static("accept-language"));
    robots(&mut res, indexable);
    res
}

/// The page of anything unknown, private or not shared.
fn gone(lang: Lang) -> Response {
    let mut res = (StatusCode::NOT_FOUND, html::not_found(lang)).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(csp) = HeaderValue::from_str(&html::CSP) {
        h.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    robots(&mut res, false);
    res
}

/// A 404 as the page, any other error as itself.
fn or_gone(r: Result<Response, AppError>, lang: Lang) -> Result<Response, AppError> {
    match r {
        Err(AppError::NotFound) => Ok(gone(lang)),
        r => r,
    }
}

fn site<'a>(base: &'a str, p: &'a Publisher, lang: Lang) -> Site<'a> {
    Site {
        base,
        slug: p.slug(),
        name: p.name(),
        indexable: p.indexable(),
        lang,
    }
}

/// `md` with its chart / mermaid blocks as images of `{at}/blocks/{n}`.
fn with_blocks(md: &str, at: &str) -> String {
    let found = media::blocks(md);
    fences::replace(md, &found, |i, f| {
        let what = match f.kind {
            RenderKind::Chart => "Chart",
            RenderKind::Mermaid => "Diagram",
        };
        format!("![{what}]({at}/blocks/{i})")
    })
}

async fn slash(Path(space): Path<String>) -> Redirect {
    Redirect::permanent(&format!("/p/{}/", urlencoding(&space)))
}

/// A path segment as typed (a slug never needs encoding; anything else is
/// encoded so it cannot leave the segment).
fn urlencoding(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn index(
    State(state): State<AppState>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let topics = read::topics(&state.db, &p).await?;
        let q = SharedAnalysesQuery {
            limit: Some(LATEST),
            ..SharedAnalysesQuery::default()
        };
        let latest = read::analyses(&state.db, &p, &Style::Web, &q).await?;
        let base = state.hosts.base_url();
        let s = site(&base, &p, lang);
        let body = html::index(&s, p.description(), &topics.items, &latest.items);
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

async fn topic(
    State(state): State<AppState>,
    Path((space, slug)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let d = read::topic(&state.db, &p, &Style::Web, &slug).await?;
        let q = SharedAnalysesQuery {
            topic: Some(d.topic.slug.clone()),
            limit: Some(TOPIC_ANALYSES),
            ..SharedAnalysesQuery::default()
        };
        let analyses = read::analyses(&state.db, &p, &Style::Web, &q).await?;
        let base = state.hosts.base_url();
        let s = site(&base, &p, lang);
        let md = with_blocks(
            &d.description,
            &s.path(&format!("/topics/{}", d.topic.slug)),
        );
        let body = html::topic(&s, &d, &html::markdown(&s, &md), &analyses.items);
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

/// An overview page's text as one markdown.
pub(crate) fn page_text(summary: &str, body: &str) -> String {
    [summary.trim(), body.trim()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

async fn page(
    State(state): State<AppState>,
    Path((space, slug, page)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let pg = read::page(&state.db, &p, &Style::Web, &slug, &page).await?;
        let base = state.hosts.base_url();
        let s = site(&base, &p, lang);
        let at = s.path(&format!("/topics/{}/overview/{}", pg.topic, pg.slug));
        let md = with_blocks(&page_text(&pg.summary, &pg.body), &at);
        let body = html::page(&s, &pg, &html::markdown(&s, &md));
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

/// An analysis as one text: summary, body and its cited sources.
fn analysis_markdown(a: &crate::sharing::views::SharedAnalysis) -> String {
    let sources: Vec<(String, String)> = a
        .sources
        .iter()
        .map(|s| (s.title.clone(), s.url.clone()))
        .collect();
    analysis_text(&a.summary, &a.body, &sources)
}

async fn analysis(
    State(state): State<AppState>,
    Path((space, slug)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let a = read::analysis(&state.db, &p, &Style::Web, &slug).await?;
        let base = state.hosts.base_url();
        let s = site(&base, &p, lang);
        let md = with_blocks(
            &analysis_markdown(&a),
            &s.path(&format!("/analyses/{}", a.slug)),
        );
        let body = html::analysis(&s, &a, &html::markdown(&s, &md));
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

async fn sitemap(
    State(state): State<AppState>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        if !p.indexable() {
            return Err(AppError::NotFound);
        }
        let entries = read::sitemap(&state.db, &p).await?;
        let base = state.hosts.base_url();
        let xml = html::sitemap(&site(&base, &p, lang), &entries);
        let headers = [
            (header::CONTENT_TYPE, "application/xml; charset=utf-8"),
            (header::CACHE_CONTROL, CACHE_PAGE),
        ];
        Ok((headers, xml).into_response())
    };
    or_gone(r.await, lang)
}

fn svg(rendered: crate::render::Rendered) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "image/svg+xml"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, crate::media::routes::CSP),
        (header::CACHE_CONTROL, CACHE_PAGE),
    ];
    (headers, rendered.svg.to_string()).into_response()
}

/// Block `n` (`{n}` as written) of `md`, drawn with the publisher's series.
async fn draw(state: &AppState, p: &Publisher, md: &str, n: &str) -> Result<Response, AppError> {
    let n: usize = n.parse().map_err(|_| AppError::NotFound)?;
    let r = media::block(&state.db, &state.render, p, md, n).await?;
    Ok(svg(r))
}

async fn topic_block(
    State(state): State<AppState>,
    Path((space, slug, n)): Path<(String, String, String)>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let d = read::topic(&state.db, &p, &Style::Web, &slug).await?;
    draw(&state, &p, &d.description, &n).await
}

async fn page_block(
    State(state): State<AppState>,
    Path((space, slug, page, n)): Path<(String, String, String, String)>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let pg = read::page(&state.db, &p, &Style::Web, &slug, &page).await?;
    draw(&state, &p, &page_text(&pg.summary, &pg.body), &n).await
}

async fn analysis_block(
    State(state): State<AppState>,
    Path((space, slug, n)): Path<(String, String, String)>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let a = read::analysis(&state.db, &p, &Style::Web, &slug).await?;
    draw(&state, &p, &analysis_markdown(&a), &n).await
}

fn raster(content_type: &'static str, bytes: bytes::Bytes) -> Response {
    let headers = [
        (header::CONTENT_TYPE, content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, crate::media::routes::CSP),
        (header::CACHE_CONTROL, CACHE_IMAGE),
    ];
    (headers, bytes).into_response()
}

async fn figure(
    State(state): State<AppState>,
    Path((space, id, sha256)): Path<(String, String, String)>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let id = Uuid::parse_str(&id).map_err(|_| AppError::NotFound)?;
    let (bytes, t) = media::figure(&state.db, state.storage.as_ref(), &p, id, &sha256).await?;
    Ok(raster(t, bytes))
}

async fn image(
    State(state): State<AppState>,
    Path((space, key)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let i = media::image(
        &state.db,
        &state.fetcher,
        &state.media_slots,
        state.storage.as_ref(),
        &p,
        &key,
    )
    .await?;
    Ok(raster(i.content_type, i.bytes))
}
