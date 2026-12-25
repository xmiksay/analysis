//! The digest feeds of a space (phase 14 B), on its own space host only, with a
//! feed token (`?token=af_…`, `space::service::feed_tokens`) — never a session
//! or an API token:
//!
//! - `GET /feeds/{space}/digests.atom`: Atom 1.0 of the latest [`LATEST`]
//!   digests, each entry the full rendered text ([`entry`]);
//! - `GET /feeds/{space}/widget.json`: the latest digest and the pinned series
//!   ([`widget`]).
//!
//! The reader is the `FeedReader` extractor (`space::scope`): another host, a
//! `{space}` other than the host's, a missing, malformed, unknown or revoked
//! token, or one of another space: the same `404` (nothing told apart). Rate
//! limited per token ([`limit`]): `429` with `Retry-After`. The documents:
//! [`service`].

pub mod atom;
pub mod entry;
pub mod limit;
pub mod service;
pub mod widget;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Serialize;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::error::ErrorBody;
use crate::shares::html::Lang;
use crate::space::scope::FeedReader;

/// Digests in the Atom feed.
pub const LATEST: u64 = 50;
const CACHE_ATOM: &str = "private, max-age=300";
const CACHE_WIDGET: &str = "private, max-age=60";

/// The feeds of a token, ready to copy.
#[derive(Debug, Serialize, ToSchema)]
pub struct FeedUrls {
    pub atom: String,
    pub widget: String,
}

/// The feeds of `slug` (served on `origin`) with `token`.
pub fn urls(origin: &str, slug: &str, token: &str) -> FeedUrls {
    let q: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", token)
        .finish();
    FeedUrls {
        atom: format!("{origin}/feeds/{slug}/digests.atom?{q}"),
        widget: format!("{origin}/feeds/{slug}/widget.json?{q}"),
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/feeds/{space}/digests.atom", get(atom_feed))
        .route("/feeds/{space}/widget.json", get(widget_json))
}

/// `Err(429)` when the reader's token has no request left.
fn limited(state: &AppState, reader: &FeedReader) -> Result<(), Response> {
    let Err(wait) = state.feed_limits.take(reader.0.token_id) else {
        return Ok(());
    };
    let body = ErrorBody {
        code: "too_many_requests",
        fields: None,
    };
    let mut res = (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response();
    let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(secs.max(1)));
    Err(res)
}

fn lang(headers: &HeaderMap) -> Lang {
    Lang::from_accept(
        headers
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|v| v.to_str().ok()),
    )
}

fn with_headers(mut res: Response, content_type: &'static str, cache: &'static str) -> Response {
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow"),
    );
    res
}

async fn atom_feed(
    State(state): State<AppState>,
    reader: FeedReader,
    headers: HeaderMap,
) -> Response {
    if let Err(res) = limited(&state, &reader) {
        return res;
    }
    let s = &reader.0.space;
    let origin = state.hosts.space_url(&s.slug);
    match service::atom(&state.db, &state.render, s, &origin, lang(&headers)).await {
        Ok(xml) => {
            let mut res = with_headers(
                xml.into_response(),
                "application/atom+xml; charset=utf-8",
                CACHE_ATOM,
            );
            // The labels follow `Accept-Language`: a cache keys on it.
            res.headers_mut()
                .insert(header::VARY, HeaderValue::from_static("accept-language"));
            res
        }
        Err(e) => e.into_response(),
    }
}

async fn widget_json(State(state): State<AppState>, reader: FeedReader) -> Response {
    if let Err(res) = limited(&state, &reader) {
        return res;
    }
    let s = &reader.0.space;
    let origin = state.hosts.space_url(&s.slug);
    match service::widget(&state.db, &state.snapshots, s, &origin).await {
        Ok(w) => with_headers(Json(w).into_response(), "application/json", CACHE_WIDGET),
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_carry_the_token_encoded() {
        let u = urls("https://acme.x.cz", "acme", "af_a b&c");
        assert_eq!(
            u.atom,
            "https://acme.x.cz/feeds/acme/digests.atom?token=af_a+b%26c"
        );
        assert_eq!(
            u.widget,
            "https://acme.x.cz/feeds/acme/widget.json?token=af_a+b%26c"
        );
    }
}
