//! Shared state and the top-level router.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, Uri, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post, put};
use sea_orm::DatabaseConnection;
use tower_http::LatencyUnit;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::auth::clients::Clients;
use crate::crypto::SecretKey;
use crate::error::AppError;
use crate::host::Hosts;
use crate::ingest::Fetcher;
use crate::mail::Mailer;
use crate::space::routes::{
    self as space_routes, connector_keys, feed_tokens, invitations, manifest, members, settings,
    tokens,
};
use crate::storage::Storage;
use crate::{
    attachments, auth, domain, feeds, health, mcp, media, openapi, render, shares, sharing, spa,
};

/// Log filter when `RUST_LOG` is unset: one INFO line per request
/// (`tower_http`), migrations and the app's own events.
pub const DEFAULT_LOG: &str = "analysis=info,tower_http=info,sea_orm_migration=info";

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
    pub hosts: Arc<Hosts>,
    /// Encrypts the spaces' OIDC client secrets and SMTP URLs.
    pub key: Arc<SecretKey>,
    /// The spaces' OIDC clients.
    pub oidc: Arc<Clients>,
    /// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`: a space's OIDC / SMTP / feeds may
    /// be on loopback or private addresses (`egress.rs`).
    pub allow_private_endpoints: bool,
    /// The egress-guarded HTTP client of feeds and articles (poll now).
    pub fetcher: Fetcher,
    /// The image proxy's fetch slots (`/api/media`).
    pub media_slots: Arc<media::slots::Slots>,
    /// The blob storage (`ANALYSIS__STORAGE_KIND`), if configured.
    pub storage: Option<Storage>,
    /// Attachment uploads / downloads buffered at once (each up to 50 MiB),
    /// per process and per space.
    pub uploads: Arc<media::slots::Slots>,
    /// `ANALYSIS__TEMP_DIR`: the temporary copies of PDFs being extracted.
    pub temp_dir: std::path::PathBuf,
    /// The PDF renderer of shares and exports (`ANALYSIS__MDCAST_URL`), if configured.
    pub pdf: Option<crate::mdcast::Renderer>,
    /// Chart / mermaid blocks to sanitized SVG, with their cache.
    pub render: Arc<crate::render::Renderer>,
    /// The series snapshots read lately (`GET /api/series/snapshot`).
    pub snapshots: Arc<crate::domain::series::snapshot_cache::SnapshotCache>,
    /// The share snapshots whose PDF failed to render lately (not retried for a while).
    pub share_pdf_failures: Arc<shares::service::public::Failures>,
    /// The series connectors' paced HTTP and base URLs (the sync worker, manual syncs).
    pub series_sync: crate::domain::series::sync::SeriesSync,
    /// The feeds' rate limit per feed token (`feeds::limit`).
    pub feed_limits: Arc<crate::feeds::limit::Limiter>,
    /// Tests: delivers the mail of every space that has SMTP configured instead of SMTP.
    pub mail_override: Option<Arc<dyn Mailer>>,
}

impl AppState {
    pub fn new(
        db: DatabaseConnection,
        public_url: &url::Url,
        key: SecretKey,
        allow_private_endpoints: bool,
    ) -> anyhow::Result<Self> {
        let fetcher = Fetcher::new(allow_private_endpoints)?;
        Ok(Self {
            db,
            hosts: Arc::new(Hosts::new(public_url)),
            key: Arc::new(key),
            oidc: Arc::new(Clients::default()),
            allow_private_endpoints,
            series_sync: crate::domain::series::sync::SeriesSync::new(
                fetcher.clone(),
                crate::connectors::Bases::default(),
                crate::domain::series::sync::http::Pauses::default(),
            ),
            fetcher,
            media_slots: Arc::default(),
            storage: None,
            uploads: Arc::new(attachments::routes::upload::slots()),
            temp_dir: std::env::temp_dir(),
            pdf: None,
            render: Arc::new(crate::render::Renderer::for_this_binary(
                crate::render::mermaid::DEFAULT_MEMORY_MB,
            )?),
            snapshots: Arc::default(),
            share_pdf_failures: Arc::default(),
            feed_limits: Arc::default(),
            mail_override: None,
        })
    }

    /// A series of the space changed (fields, topics, points): its cached
    /// charts and snapshots go.
    pub fn series_changed(&self, space_id: uuid::Uuid) {
        self.render.forget_charts(space_id);
        self.snapshots.forget_space(space_id);
    }
}

/// `/api/*` is JSON only (unknown paths → `{"code":"not_found"}`, wrong
/// method → `{"code":"method_not_allowed"}`); every other path is the
/// embedded SPA, for `GET` / `HEAD` only.
pub fn router(state: AppState) -> Router {
    // Host-classified and authenticated (`auth::layer`): unknown hosts get 404 here.
    let app = Router::new()
        .route("/context", get(auth::routes::context))
        .route("/me", get(auth::routes::me))
        .route("/auth/login", get(auth::routes::login))
        .route("/auth/callback", get(auth::routes::callback))
        .route("/auth/logout", post(auth::routes::logout))
        .route(
            "/space",
            put(space_routes::update).delete(space_routes::delete),
        )
        .route("/space/manifest", get(manifest::get))
        .route("/space/settings", get(settings::get))
        .route("/space/settings/oidc", put(settings::set_oidc))
        .route(
            "/space/settings/smtp",
            put(settings::set_smtp).delete(settings::clear_smtp),
        )
        .route("/space/settings/smtp/test", post(settings::test_smtp))
        .route("/space/settings/access", put(settings::set_access))
        .route("/space/connector-keys", get(connector_keys::list))
        .route(
            "/space/connector-keys/{provider}",
            put(connector_keys::set).delete(connector_keys::delete),
        )
        .route("/members", get(members::list))
        .route(
            "/members/{user_id}",
            put(members::set_role).delete(members::remove),
        )
        .route(
            "/invitations",
            get(invitations::list).post(invitations::create),
        )
        .route(
            "/invitations/{id}",
            axum::routing::delete(invitations::revoke),
        )
        .route("/invitations/{token}/accept", post(invitations::accept))
        .route("/tokens", get(tokens::list).post(tokens::create))
        .route("/tokens/{id}", axum::routing::delete(tokens::revoke))
        .route(
            "/feed-tokens",
            get(feed_tokens::list).post(feed_tokens::create),
        )
        .route(
            "/feed-tokens/{id}",
            axum::routing::delete(feed_tokens::revoke),
        )
        .merge(domain::router())
        .route("/media/{key}", get(media::routes::get))
        .merge(attachments::routes::router())
        .merge(shares::routes::router())
        .merge(sharing::routes::router())
        .route("/render", post(render::routes::render))
        .route("/mcp", any(mcp::serve))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::layer));

    // Probes answer on any host (k8s calls them by pod IP).
    let api = Router::new()
        .route("/live", get(health::live))
        .route("/health", get(health::health))
        .route("/openapi.json", get(openapi::openapi_json))
        .merge(app)
        // Applies to the routes above only: keep it after the last `.route`.
        .method_not_allowed_fallback(method_not_allowed);

    Router::new()
        .nest("/api", api)
        // The public shares: base host only (`shares::public`), never the SPA.
        .merge(shares::public::router(state.clone()))
        // The public spaces' pages: base host only (`sharing::public`), never the SPA.
        .merge(sharing::public::router(state.clone()))
        // The digest feeds: space hosts only, with a feed token (`feeds`).
        .merge(feeds::router())
        .fallback(fallback)
        .layer(middleware::from_fn_with_state(
            crate::server::REQUEST_TIMEOUT,
            crate::server::request_timeout,
        ))
        .layer(middleware::map_response(harden))
        .layer(
            TraceLayer::new_for_http()
                // Path only: query strings may carry tokens (invitations, OIDC callbacks).
                .make_span_with(|req: &Request<Body>| {
                    tracing::info_span!("request", method = %req.method(), path = %log_path(req.uri().path()))
                })
                .on_response(
                    DefaultOnResponse::new()
                        .level(Level::INFO)
                        .latency_unit(LatencyUnit::Millis),
                )
                // AppError already logs a 5xx's cause and the response line carries
                // its status: the default ERROR line would log it twice.
                .on_failure(()),
        )
        .with_state(state)
}

/// The CSP of every response without its own: no framing; images only from
/// the app itself (the article image proxy) — a third-party image in a text,
/// whatever slipped past the rewrite, is never loaded; scripts only the SPA's
/// own files (no inline script, no `eval`), no plugins, no `<base>` elsewhere —
/// the line behind the server-sanitized inline SVG of charts and diagrams.
/// Styles stay open: Vue and inline SVG set them.
pub const CSP: &str = "frame-ancestors 'none'; img-src 'self' data:; script-src 'self'; \
                       object-src 'none'; base-uri 'self'";

/// Anti-framing (clickjacking) and sniffing protection on every response, the SPA included
/// (a CSP a route set itself stays: it must keep `frame-ancestors 'none'`, unit-tested).
async fn harden(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // A route's own policy (`media`, attachments: a stricter one) is kept.
    h.entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(CSP));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    res
}

/// One fallback for both: a nested router's own fallback misses `/api/`.
async fn fallback(method: Method, uri: Uri) -> Response {
    if is_api(uri.path()) {
        AppError::NotFound.into_response()
    } else if method == Method::GET || method == Method::HEAD {
        spa::serve(uri).await
    } else {
        let mut res = method_not_allowed().await;
        res.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
        res
    }
}

async fn method_not_allowed() -> Response {
    AppError::MethodNotAllowed.into_response()
}

fn is_api(path: &str) -> bool {
    path.strip_prefix("/api")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The path as logged: invitation tokens (`/invite/{token}`,
/// `/api/invitations/{token}/accept`) and share tokens (`/s/{token}/…`) are
/// credentials and never reach the logs.
fn log_path(path: &str) -> std::borrow::Cow<'_, str> {
    if path.starts_with("/invite/") {
        return "/invite/<redacted>".into();
    }
    if let Some(rest) = path.strip_prefix("/s/") {
        return match rest.split_once('/') {
            Some((_, tail)) => format!("/s/<redacted>/{tail}").into(),
            None => "/s/<redacted>".into(),
        };
    }
    match path.strip_prefix("/api/invitations/") {
        Some(rest) if rest.ends_with("/accept") => "/api/invitations/<redacted>/accept".into(),
        _ => path.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{CSP, is_api, log_path};

    #[test]
    fn the_default_policy_restricts_scripts() {
        let directives: Vec<&str> = CSP.split(';').map(str::trim).collect();
        for d in [
            "frame-ancestors 'none'",
            "img-src 'self' data:",
            "script-src 'self'",
            "object-src 'none'",
            "base-uri 'self'",
        ] {
            assert!(directives.contains(&d), "{d}: {CSP}");
        }
        assert!(!CSP.contains("unsafe"), "{CSP}");
        assert!(!CSP.contains("style-src"), "{CSP}");
        // The installable app (phase 14 E): its service worker falls back to `script-src 'self'`,
        // its manifest (`/api/space/manifest`) to no rule at all — a `default-src` would block it.
        for d in ["default-src", "worker-src", "manifest-src"] {
            assert!(!CSP.contains(d), "{d}: {CSP}");
        }
    }

    #[test]
    fn every_policy_forbids_framing() {
        // `harden` keeps a route's own policy: each must carry it too.
        let share = crate::shares::html::CSP.as_str();
        let public = crate::sharing::public::html::CSP.as_str();
        for csp in [CSP, crate::media::routes::CSP, share, public] {
            let directives: Vec<&str> = csp.split(';').map(str::trim).collect();
            assert!(directives.contains(&"frame-ancestors 'none'"), "{csp}");
        }
    }

    #[test]
    fn invitation_tokens_are_not_logged() {
        assert_eq!(log_path("/invite/s3cret"), "/invite/<redacted>");
        assert_eq!(
            log_path("/api/invitations/s3cret/accept"),
            "/api/invitations/<redacted>/accept"
        );
        for kept in [
            "/api/invitations",
            "/api/invitations/123",
            "/api/members",
            "/",
        ] {
            assert_eq!(log_path(kept), kept);
        }
    }

    #[test]
    fn share_tokens_are_not_logged() {
        assert_eq!(log_path("/s/s3cret"), "/s/<redacted>");
        assert_eq!(log_path("/s/s3cret/pdf"), "/s/<redacted>/pdf");
        assert_eq!(log_path("/s/s3cret/img/abc"), "/s/<redacted>/img/abc");
        for kept in ["/s", "/sx/y", "/api/shares/1"] {
            assert_eq!(log_path(kept), kept);
        }
    }

    #[test]
    fn classifies_api_paths() {
        for p in ["/api", "/api/", "/api/nope", "/api/x.js"] {
            assert!(is_api(p), "{p}");
        }
        for p in ["/", "/apis", "/api-docs", "/topics/api"] {
            assert!(!is_api(p), "{p}");
        }
    }
}
