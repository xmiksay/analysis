//! The pure rules of a stored file: its type by its bytes, its name, and the
//! `Content-Disposition` of a download.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::domain::validate;

/// Characters of a stored file name.
pub const FILENAME_MAX: usize = 255;
/// The type of bytes nothing below recognizes.
pub const OCTET_STREAM: &str = "application/octet-stream";
pub const PDF: &str = "application/pdf";

/// The type `bytes` show by their signature (never the client's or the
/// server's claim): PDF, the raster images, ZIP, gzip, UTF-8 text without
/// control characters; else [`OCTET_STREAM`].
pub fn sniff(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(crate::ingest::fetch::PDF_MAGIC) {
        PDF
    } else if let Some(image) = crate::media::sniff(bytes) {
        image
    } else if bytes.starts_with(b"PK\x03\x04") {
        "application/zip"
    } else if bytes.starts_with(&[0x1f, 0x8b]) {
        "application/gzip"
    } else if !bytes.is_empty() && is_text(bytes) {
        "text/plain; charset=utf-8"
    } else {
        OCTET_STREAM
    }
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
    fn types_by_signature() {
        assert_eq!(sniff(b"%PDF-1.7\n..."), PDF);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(sniff(b"PK\x03\x04rest"), "application/zip");
        assert_eq!(sniff(&[0x1f, 0x8b, 8, 0]), "application/gzip");
        assert_eq!(
            sniff("plain čeština\n".as_bytes()),
            "text/plain; charset=utf-8"
        );
        assert_eq!(sniff(b"<svg onload=x>"), "text/plain; charset=utf-8");
        assert_eq!(sniff(b"bin\x00ary"), OCTET_STREAM);
        assert_eq!(sniff(&[0xff, 0xfe, 0x00]), OCTET_STREAM);
        assert_eq!(sniff(b""), OCTET_STREAM);
        // A multi-byte character cut by the window is still text.
        let mut long = "a".repeat(64 * 1024 - 1).into_bytes();
        long.extend("č".as_bytes());
        assert_eq!(sniff(&long), "text/plain; charset=utf-8");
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
