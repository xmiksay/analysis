//! The kit of the server-rendered public HTML: the share page (`/s/`,
//! `shares::html`), the public spaces' pages (`/p/`, `sharing::public`) and
//! the feeds' entries (`feeds::entry`). Here: the language and labels
//! ([`Lang`], [`Label`]), the markdown renderer, description and escaping
//! ([`markdown`]), the pages' style and its CSP hash ([`page_css!`], [`csp`]),
//! the document shell ([`Head`], [`document`], [`not_found_page`]) and the
//! responses (headers, robots, the base-host gate).

mod lang;
pub mod markdown;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest as _, Sha256};

pub use self::lang::{Label, Lang};
pub use self::markdown::{body_with, body_with_links, description, escape};
use crate::app::AppState;
use crate::error::AppError;
use crate::host::Site;

/// The pages' style as one literal (its CSP hash is over the final string):
/// the base rules with a page's own rules spliced in at four points — after
/// the layout, after the header rules, after the links and images, and at
/// the end of the dark-mode block. The share page adds none (`""` each), the
/// public spaces' pages their nav, banner and chart rules.
macro_rules! page_css {
    ($layout:literal, $header:literal, $images:literal, $dark:literal) => {
        concat!(
            "body{margin:0;font:16px/1.6 system-ui,sans-serif;color:#1f2328;background:#fff}",
            "main{max-width:46rem;margin:0 auto;padding:1.5rem 1rem 3rem}",
            $layout,
            "header{border-bottom:1px solid #d0d7de;margin-bottom:1.5rem}",
            ".meta{color:#59636e;font-size:.875rem;margin:0}h1{line-height:1.25}",
            $header,
            "a{color:#0969da}img,svg{max-width:100%;height:auto}main{overflow-wrap:break-word}",
            $images,
            "pre{overflow:auto;background:#f6f8fa;padding:.75rem}code{font-size:.875em}",
            "table{border-collapse:collapse;display:block;overflow-x:auto}",
            "td,th{border:1px solid #d0d7de;padding:.25rem .5rem}",
            "blockquote{margin:0;padding-left:1rem;border-left:3px solid #d0d7de;color:#59636e}",
            "@media(prefers-color-scheme:dark){body{color:#e6edf3;background:#0d1117}",
            "a{color:#4493f8}pre{background:#161b22}.meta,blockquote{color:#9198a1}",
            $dark,
            "}"
        )
    };
}
pub(crate) use page_css;

/// The CSP of a page styled by `css`: nothing but its own images and that
/// inline style.
pub fn csp(css: &str) -> String {
    let hash = STANDARD.encode(Sha256::digest(css.as_bytes()));
    format!(
        "default-src 'none'; img-src 'self'; style-src 'sha256-{hash}'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'"
    )
}

/// The `robots` meta / `X-Robots-Tag` value.
pub fn robots_value(indexable: bool) -> &'static str {
    if indexable {
        "index, follow"
    } else {
        "noindex, nofollow"
    }
}

/// A page's `<head>`.
pub struct Head<'a> {
    pub lang: Lang,
    pub indexable: bool,
    /// The page's absolute URL (`canonical`, `og:url`).
    pub canonical: Option<&'a str>,
    pub title: &'a str,
    /// The text whose start is the description.
    pub text: &'a str,
    /// `og:site_name`.
    pub site_name: Option<&'a str>,
    pub css: &'a str,
}

/// The whole document: `head` and `body` (the inside of `<body>`).
pub fn document(head: &Head, body: &str) -> String {
    let title = escape(head.title);
    let desc = escape(&description(head.text));
    let canonical = head.canonical.map_or_else(String::new, |url| {
        let url = escape(url);
        format!(
            "<link rel=\"canonical\" href=\"{url}\"><meta property=\"og:url\" content=\"{url}\">"
        )
    });
    let site_name = head.site_name.map_or_else(String::new, |name| {
        format!(
            "<meta property=\"og:site_name\" content=\"{}\">",
            escape(name)
        )
    });
    format!(
        "<!doctype html>\n<html lang=\"{code}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<meta name=\"robots\" content=\"{robots}\">{canonical}\
<title>{title}</title><meta name=\"description\" content=\"{desc}\">\
<meta property=\"og:type\" content=\"article\"><meta property=\"og:title\" content=\"{title}\">\
{site_name}<meta property=\"og:description\" content=\"{desc}\"><style>{css}</style></head>\
<body>{body}</body></html>\n",
        code = head.lang.code(),
        robots = robots_value(head.indexable),
        css = head.css,
    )
}

/// The bare page of a link or page not found: `title` and `text` (labels,
/// not escaped).
pub fn not_found_page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\">\
<meta name=\"robots\" content=\"noindex, nofollow\"><title>{title}</title></head>\
<body><h1>{title}</h1><p>{text}</p></body></html>\n"
    )
}

/// `body` as an HTML answer under the page's `csp`, cached as `cache`.
pub fn html_response(status: StatusCode, body: String, csp: &str, cache: &'static str) -> Response {
    let mut res = (status, body).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(csp) = HeaderValue::from_str(csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

/// Sets the `X-Robots-Tag` of `res`.
pub fn robots(res: &mut Response, indexable: bool) {
    res.headers_mut().insert(
        "x-robots-tag",
        HeaderValue::from_static(robots_value(indexable)),
    );
}

/// Middleware: a (JSON) 404 on every host but the base host.
pub async fn base_only(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let site = crate::auth::request_authority(&req).and_then(|a| state.hosts.classify(&a));
    if site == Some(Site::Base) {
        next.run(req).await
    } else {
        AppError::NotFound.into_response()
    }
}

/// Response mapper: `noindex` on every answer.
pub async fn noindex(mut res: Response) -> Response {
    robots(&mut res, false);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_hashes_the_style() {
        let css = page_css!("", "", "", "");
        let hash = STANDARD.encode(Sha256::digest(css.as_bytes()));
        let p = csp(css);
        assert!(p.contains(&format!("style-src 'sha256-{hash}'")), "{p}");
        assert!(p.contains("frame-ancestors 'none'") && p.contains("default-src 'none'"));
        assert!(!p.contains("script-src"), "{p}");
    }

    #[test]
    fn the_head_shows_canonical_and_site_name_only_when_given() {
        let mut head = Head {
            lang: Lang::Cs,
            indexable: false,
            canonical: None,
            title: "T <1>",
            text: "Text **b**",
            site_name: None,
            css: "x{}",
        };
        let bare = document(&head, "<main></main>");
        assert!(
            bare.starts_with("<!doctype html>\n<html lang=\"cs\">"),
            "{bare}"
        );
        assert!(bare.contains("content=\"noindex, nofollow\"><title>T &lt;1&gt;</title>"));
        assert!(!bare.contains("canonical") && !bare.contains("og:site_name"));
        assert!(bare.ends_with("<style>x{}</style></head><body><main></main></body></html>\n"));
        head.indexable = true;
        head.canonical = Some("https://a.test/p/x?a&b");
        head.site_name = Some("S & co");
        let full = document(&head, "");
        assert!(full.contains(
            "content=\"index, follow\"><link rel=\"canonical\" href=\"https://a.test/p/x?a&amp;b\">"
        ));
        assert!(full.contains(
            "<meta property=\"og:site_name\" content=\"S &amp; co\">\
             <meta property=\"og:description\" content=\"Text b\">"
        ));
    }
}
