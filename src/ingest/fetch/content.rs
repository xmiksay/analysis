//! What a fetched body is: its media type, an article's format, and its text.

use url::Url;

use super::super::convert::Format;

/// The media type of a `Content-Type` (lowercase, no parameters).
fn essence(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// What an article response is: HTML (`text/html`, `application/xhtml+xml`)
/// or markdown (`text/markdown`, `text/x-markdown`); `None`: unsupported.
pub fn article_format(content_type: Option<&str>) -> Option<Format> {
    match essence(content_type?).as_str() {
        "text/html" | "application/xhtml+xml" => Some(Format::Html),
        "text/markdown" | "text/x-markdown" => Some(Format::Markdown),
        _ => None,
    }
}

/// Whether the answer of a `.md` variant (from `url`, after redirects) is
/// markdown: `text/markdown`, `text/x-markdown`, or `text/plain` from a URL
/// whose path ends with `.md`.
pub fn is_markdown_variant(content_type: Option<&str>, url: &Url) -> bool {
    let Some(ct) = content_type else {
        return false;
    };
    match essence(ct).as_str() {
        "text/markdown" | "text/x-markdown" => true,
        "text/plain" => url.path().to_ascii_lowercase().ends_with(".md"),
        _ => false,
    }
}

/// The body as text: the `Content-Type` charset (a BOM wins), else UTF-8;
/// invalid sequences become U+FFFD.
pub fn decode(bytes: &[u8], content_type: Option<&str>) -> String {
    let label = content_type.and_then(|ct| {
        ct.split(';').skip(1).find_map(|p| {
            let (k, v) = p.split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("charset")
                .then(|| v.trim().trim_matches('"'))
        })
    });
    let encoding = label
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    encoding.decode(bytes).0.into_owned()
}
