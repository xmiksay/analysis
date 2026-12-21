//! The pure rules of a stored file: what an upload is (its [`Kind`], by its
//! bytes), its name, and the `Content-Disposition` of a download.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::domain::validate;

/// Characters of a stored file name.
pub const FILENAME_MAX: usize = 255;
pub const PDF: &str = "application/pdf";
pub const TEXT: &str = "text/plain; charset=utf-8";
pub const HTML: &str = "text/html; charset=utf-8";

/// What an attachment may be made of: a document (its text kept as
/// markdown, the bytes never stored) or a raster image (stored as it is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pdf,
    /// Plain text or markdown (the converter's markdown side).
    Text,
    Html,
    /// Its detected type (`image/png` …).
    Image(&'static str),
}

impl Kind {
    pub fn content_type(self) -> &'static str {
        match self {
            Kind::Pdf => PDF,
            Kind::Text => TEXT,
            Kind::Html => HTML,
            Kind::Image(t) => t,
        }
    }
}

/// The kind of `bytes` sent as `filename`, `None` when it is not accepted.
/// The bytes decide acceptance (never the client's or the server's type): a
/// PDF signature, a raster image ([`crate::media::sniff`]), else UTF-8 text
/// without control characters that is not SVG ([`is_svg`]). Text is HTML
/// when it starts with an HTML tag ([`starts_html`]), its name ends with
/// `.html` / `.htm` / `.xhtml`, or `served_html` (a download's server said
/// `text/html`: a hint between text and HTML only).
pub fn kind(bytes: &[u8], filename: &str, served_html: bool) -> Option<Kind> {
    let name = filename.to_ascii_lowercase();
    if bytes.starts_with(crate::ingest::fetch::PDF_MAGIC) {
        Some(Kind::Pdf)
    } else if let Some(image) = crate::media::sniff(bytes) {
        Some(Kind::Image(image))
    } else if bytes.is_empty() || !is_text(bytes) || is_svg(bytes, &name) {
        None
    } else if served_html
        || starts_html(bytes)
        || [".html", ".htm", ".xhtml"]
            .iter()
            .any(|e| name.ends_with(e))
    {
        Some(Kind::Html)
    } else {
        Some(Kind::Text)
    }
}

/// The text after a BOM, white space, `<!-- … -->` comments and an `<?xml
/// … ?>` declaration (on the first 64 KiB); empty when one of them is not
/// closed there.
fn prolog_skipped(bytes: &[u8]) -> &[u8] {
    let head = bytes.get(..64 * 1024).unwrap_or(bytes);
    let mut rest = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    loop {
        rest = rest.trim_ascii_start();
        let end = if starts_ci(rest, b"<!--") {
            b"-->".as_slice()
        } else if starts_ci(rest, b"<?xml") {
            b"?>".as_slice()
        } else {
            return rest;
        };
        rest = match rest.windows(end.len()).position(|w| w == end) {
            Some(i) => rest.get(i + end.len()..).unwrap_or_default(),
            None => return &[],
        };
    }
}

fn starts_ci(s: &[u8], prefix: &[u8]) -> bool {
    s.get(..prefix.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(prefix))
}

/// `s` starts with `<tag` (any case) followed by its end: white space, `>`,
/// `/` or the end of `s` (`<header` is no `<head`).
fn starts_tag(s: &[u8], tag: &[u8]) -> bool {
    starts_ci(s, tag)
        && s.get(tag.len())
            .is_none_or(|&b| b.is_ascii_whitespace() || b == b'>' || b == b'/')
}

/// After the prolog: `<!doctype html`, `<html`, `<head` or `<body`.
fn starts_html(bytes: &[u8]) -> bool {
    let rest = prolog_skipped(bytes);
    [&b"<!doctype html"[..], b"<html", b"<head", b"<body"]
        .iter()
        .any(|tag| starts_tag(rest, tag))
}

/// SVG (text, but an image the system does not take): `<svg` or `<!doctype
/// svg` after the prolog, or a `.svg` / `.svgz` name.
fn is_svg(bytes: &[u8], name: &str) -> bool {
    let rest = prolog_skipped(bytes);
    starts_tag(rest, b"<svg")
        || starts_tag(rest, b"<!doctype svg")
        || name.ends_with(".svg")
        || name.ends_with(".svgz")
}

/// UTF-8 (a sequence cut at the end allowed) without C0 controls but `\t`,
/// `\n`, `\r`, `\f`: judged on the first 64 KiB.
fn is_text(bytes: &[u8]) -> bool {
    let head = bytes.get(..64 * 1024).unwrap_or(bytes);
    let valid = match std::str::from_utf8(head) {
        Ok(_) => head.len(),
        // Only a sequence cut by the 64 KiB window (or the end) is fine.
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(_) => return false,
    };
    head.get(..valid)
        .unwrap_or_default()
        .iter()
        .all(|&b| b >= b' ' || matches!(b, b'\t' | b'\n' | b'\r' | 0x0c))
}

/// A file name as stored: its last path segment (`/` or `\`), one line
/// without control characters, trimmed, at most [`FILENAME_MAX`] characters;
/// `fallback` when nothing is left.
pub fn filename(raw: &str, fallback: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = validate::stored_line(last.to_string())
        .trim()
        .chars()
        .take(FILENAME_MAX)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        fallback.to_string()
    } else {
        name.to_string()
    }
}

/// The file name of a downloaded URL: its last path segment, decoded.
pub fn filename_of(url: &url::Url) -> String {
    let last = url.path_segments().and_then(|mut s| s.next_back());
    let decoded = last.map(|s| percent_decode_str(s).decode_utf8_lossy().into_owned());
    filename(decoded.as_deref().unwrap_or_default(), "download")
}

/// RFC 5987 `attr-char`s stay, everything else is percent-encoded.
const ATTR: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'-')
    .remove(b'.')
    .remove(b'^')
    .remove(b'_')
    .remove(b'`')
    .remove(b'|')
    .remove(b'~');

/// `attachment; filename="…"; filename*=UTF-8''…`: an ASCII fallback of
/// letters, digits, space and `-_.()` (anything else as `_`: a name like
/// `x filename*=UTF-8''evil.html; y` must not read as a parameter to a naive
/// parser) and the exact name percent-encoded.
pub fn disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')') => c,
            _ => '_',
        })
        .collect();
    let exact = utf8_percent_encode(name, ATTR);
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{exact}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_their_bytes() {
        assert_eq!(kind(b"%PDF-1.7\n...", "x.txt", true), Some(Kind::Pdf));
        assert_eq!(
            kind(b"\x89PNG\r\n\x1a\n....", "x.pdf", false),
            Some(Kind::Image("image/png"))
        );
        assert_eq!(
            kind("plain čeština\n".as_bytes(), "a.md", false),
            Some(Kind::Text)
        );
        for refused in [
            &b"PK\x03\x04rest"[..],
            &[0x1f, 0x8b, 8, 0],
            b"bin\x00ary",
            &[0xff, 0xfe, 0x00],
            b"",
        ] {
            assert_eq!(kind(refused, "a.txt", true), None, "{refused:?}");
        }
        // A multi-byte character cut by the window is still text.
        let mut long = "a".repeat(64 * 1024 - 1).into_bytes();
        long.extend("č".as_bytes());
        assert_eq!(kind(&long, "a", false), Some(Kind::Text));
    }

    #[test]
    fn svg_is_refused() {
        for (bytes, name) in [
            (&b"<svg onload=x>"[..], "a.txt"),
            (
                b"\xef\xbb\xbf <SVG xmlns='http://www.w3.org/2000/svg'/>",
                "a",
            ),
            (b"<?xml version=\"1.0\"?>\n<!-- by hand -->\n<svg>", "a"),
            (
                b"<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\"><svg>",
                "a",
            ),
            (b"plain words", "Logo.SVG"),
            (b"plain words", "logo.svgz"),
        ] {
            // Also when a server calls it HTML.
            assert_eq!(kind(bytes, name, true), None, "{name}: {bytes:?}");
        }
        // `<svgx` is no SVG tag; an SVG inside HTML is HTML.
        assert_eq!(kind(b"<svgx>", "a", false), Some(Kind::Text));
        assert_eq!(kind(b"<html><svg>", "a", false), Some(Kind::Html));
    }

    #[test]
    fn html_by_its_start_or_its_name() {
        for (bytes, name) in [
            (&b"<!DOCTYPE html><p>x"[..], "a.txt"),
            (b"\xef\xbb\xbf \n <html lang=cs>", "a"),
            (b"<HTML>", "page"),
            (b"<html", "page"),
            (b"<head><title>x</title></head>", "a"),
            (b"<BODY class=x>", "a"),
            (b"<body/>", "a"),
            (b"<!-- a --> <!-- b -->\n<!doctype html>", "a"),
            (b"<?xml version=\"1.0\"?><!-- c --><html xmlns=x>", "a"),
            (b"<p>x</p>", "Page.HTM"),
            (b"plain", "a.xhtml"),
            (b"plain", "a.html"),
        ] {
            assert_eq!(kind(bytes, name, false), Some(Kind::Html), "{name}");
        }
        for (bytes, name) in [
            (&b"<p>x</p>"[..], "a.md"),
            (b"text <html>", "a.txt"),
            (b"<htm", "a"),
            (b"<header>x</header>", "a"),
            (b"<bodyguard>", "a"),
            (b"<!-- never closed <html>", "a"),
            (b"<?xml version=\"1.0\"?><note/>", "a"),
        ] {
            assert_eq!(kind(bytes, name, false), Some(Kind::Text), "{name}");
        }
        // The server's `text/html` tells HTML from text, never more.
        assert_eq!(kind(b"<p>x</p>", "a.md", true), Some(Kind::Html));
        assert_eq!(kind(b"bin\x00ary", "a.html", true), None);
        assert_eq!(Kind::Html.content_type(), HTML);
        assert_eq!(Kind::Image("image/gif").content_type(), "image/gif");
    }

    #[test]
    fn names_are_one_safe_segment() {
        assert_eq!(filename("C:\\Users\\x\\report.pdf", "file"), "report.pdf");
        assert_eq!(filename("../../etc/passwd", "file"), "passwd");
        assert_eq!(filename(" a\nb.txt ", "file"), "a b.txt");
        assert_eq!(filename("dir/", "file"), "file");
        assert_eq!(
            filename(&"x".repeat(300), "file").chars().count(),
            FILENAME_MAX
        );
        let url = url::Url::parse("https://x.cz/docs/Zpr%C3%A1va%201.pdf?x=1").expect("url");
        assert_eq!(filename_of(&url), "Zpráva 1.pdf");
        let root = url::Url::parse("https://x.cz/").expect("url");
        assert_eq!(filename_of(&root), "download");
    }

    #[test]
    fn dispositions_quote_safely() {
        assert_eq!(
            disposition("Zpráva \"1\".pdf"),
            "attachment; filename=\"Zpr_va _1_.pdf\"; \
             filename*=UTF-8''Zpr%C3%A1va%20%221%22.pdf"
        );
        assert_eq!(
            disposition("a;b\\c.txt"),
            "attachment; filename=\"a_b_c.txt\"; filename*=UTF-8''a%3Bb%5Cc.txt"
        );
        assert_eq!(
            disposition("x filename*=UTF-8''evil.html; y (1).pdf"),
            "attachment; filename=\"x filename__UTF-8__evil.html_ y (1).pdf\"; \
             filename*=UTF-8''x%20filename%2A%3DUTF-8%27%27evil.html%3B%20y%20%281%29.pdf"
        );
    }
}
