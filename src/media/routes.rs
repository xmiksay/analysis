//! `GET /api/media/{key}`.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};

use super::service::{self, Served};
use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::space::scope::Viewer;

/// The image may still be opened as a document (a new tab): no script, no
/// subresource, no framing.
pub const CSP: &str = "sandbox; default-src 'none'; frame-ancestors 'none'";
/// A fetched image: the upstream may change it.
const CACHE_FETCHED: &str = "private, max-age=86400";
/// A stored blob: its bytes never change under its `ETag`.
const CACHE_STORED: &str = "private, max-age=604800";

#[utoipa::path(
    operation_id = "get_media",
    get, path = "/api/media/{key}", tag = "media", params(("key" = String, Path)),
    responses(
        (status = 200, description = "An image of the space's articles (registered when the \
            article was stored): its stored copy (a `store` source, once downloaded: `ETag` = \
            its SHA-256, `Cache-Control: private, max-age=604800`), else fetched now through \
            the egress rule (`Cache-Control: private, max-age=86400`); PNG, JPEG, GIF, WebP or \
            AVIF by its bytes, typed as detected (viewer+)",
            content_type = "image/*", body = String),
        (status = 304, description = "`If-None-Match` names the stored copy's `ETag`"),
        (status = 404, description = "No such key in the space", body = ErrorBody),
        (status = 502, description = "`media_unavailable`: no fetch slot free within 2 s, \
            the upstream failed, timed out (10 s in all), was refused by the egress rule, \
            answered more than 5 MiB or not a raster image; `Cache-Control: no-store`",
            body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let tags = entity_tags(&headers);
    let served = service::image(
        &state.db,
        &state.fetcher,
        &state.media_slots,
        state.storage.as_ref(),
        scope.space_id,
        &key,
        &tags,
    )
    .await;
    let image = match served {
        Ok(Served::Image(image)) => image,
        Ok(Served::NotModified { sha256 }) => {
            let headers = [
                (header::ETAG, quoted(&sha256)),
                (header::CACHE_CONTROL, CACHE_STORED.to_string()),
            ];
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
        }
        // A failure may be gone in a moment: never cached.
        Err(e) => return Ok(([(header::CACHE_CONTROL, "no-store")], e).into_response()),
    };
    let cache = match image.sha256 {
        Some(_) => CACHE_STORED,
        None => CACHE_FETCHED,
    };
    let headers = [
        (header::CONTENT_TYPE, image.content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::CACHE_CONTROL, cache),
        (header::CONTENT_DISPOSITION, "inline"),
    ];
    let mut res = (headers, image.bytes).into_response();
    if let Some(tag) = image.sha256.as_deref().map(quoted)
        && let Ok(value) = tag.parse()
    {
        res.headers_mut().insert(header::ETAG, value);
    }
    Ok(res)
}

pub(crate) fn quoted(sha256: &str) -> String {
    format!("\"{sha256}\"")
}

/// The entity tags of `If-None-Match`, unquoted (weak ones too: a stored
/// blob's bytes are its tag).
pub(crate) fn entity_tags(headers: &HeaderMap) -> Vec<&str> {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().trim_start_matches("W/").trim_matches('"'))
        .filter(|t| !t.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_none_match_lists_are_unquoted() {
        let mut h = HeaderMap::new();
        h.append(
            header::IF_NONE_MATCH,
            "\"a\", W/\"b\"".parse().expect("value"),
        );
        h.append(header::IF_NONE_MATCH, "c".parse().expect("value"));
        assert_eq!(entity_tags(&h), ["a", "b", "c"]);
        assert!(entity_tags(&HeaderMap::new()).is_empty());
    }
}
