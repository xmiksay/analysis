//! The Vue SPA (`frontend/dist`), served for every path outside `/api`.
//!
//! Release builds embed the files at compile time; debug builds read them
//! from disk on each request, so `make dev-server` picks up a rebuilt SPA.

use std::borrow::Cow;

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "frontend/dist"]
struct Assets;

const INDEX: &str = "index.html";

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if let Some(file) = Assets::get(path) {
        return file_response(path, file.data);
    }
    // A missing bundle file must stay a 404: answering index.html would make
    // the browser parse HTML as a script or stylesheet. Only `assets/` is
    // checked: client routes may end in a dot segment (`/topics/node.js`,
    // `/sources/reuters.com`) and must reach the Vue router.
    if is_asset(path) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    // A client-side route: the Vue router resolves it from index.html.
    match Assets::get(INDEX) {
        Some(file) => file_response(INDEX, file.data),
        None => (StatusCode::SERVICE_UNAVAILABLE, "frontend not built").into_response(),
    }
}

/// Vite's build output (JS, CSS, fonts), content-hashed.
fn is_asset(path: &str) -> bool {
    path.starts_with("assets/")
}

/// Vite content-hashes every file under `assets/`, so its URL never changes
/// content. Anything else — index.html above all — must revalidate, or a
/// cached index.html keeps pointing at a previous build's bundles.
fn cache_control(path: &str) -> &'static str {
    if is_asset(path) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

fn file_response(path: &str, data: Cow<'static, [u8]>) -> Response {
    let body = match data {
        Cow::Borrowed(b) => Bytes::from_static(b),
        Cow::Owned(v) => Bytes::from(v),
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    (
        [
            (header::CONTENT_TYPE, mime.as_ref()),
            (header::CACHE_CONTROL, cache_control(path)),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashed_assets_are_immutable() {
        assert_eq!(
            cache_control("assets/index-B4x9.js"),
            "public, max-age=31536000, immutable"
        );
    }

    #[test]
    fn other_files_revalidate() {
        assert_eq!(cache_control(INDEX), "no-cache");
        assert_eq!(cache_control("favicon.svg"), "no-cache");
    }

    #[test]
    fn only_assets_dir_is_a_hard_404() {
        assert!(is_asset("assets/app.js"));
        for route in ["topics/node.js", "sources/reuters.com", "favicon.ico", ""] {
            assert!(!is_asset(route), "{route}");
        }
    }

    #[tokio::test]
    async fn missing_file_is_404() {
        let res = serve(Uri::from_static("/assets/missing-0000.js")).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
}
