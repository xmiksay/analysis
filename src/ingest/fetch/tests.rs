use super::*;
use crate::ingest::convert::Format;

#[test]
fn article_content_types() {
    for ok in [
        "text/html",
        "text/html; charset=utf-8",
        "TEXT/HTML",
        "application/xhtml+xml",
    ] {
        assert_eq!(article_format(Some(ok)), Some(Format::Html), "{ok}");
    }
    for md in [
        "text/markdown",
        "text/markdown; charset=utf-8",
        "text/x-markdown",
    ] {
        assert_eq!(article_format(Some(md)), Some(Format::Markdown), "{md}");
    }
    for bad in [
        "application/pdf",
        "text/plain",
        "image/png",
        "application/json",
        "",
    ] {
        assert_eq!(article_format(Some(bad)), None, "{bad}");
    }
    assert_eq!(article_format(None), None);
}

#[test]
fn redirect_policy() {
    let check = |u: &str, previous| redirect_allowed(&Url::parse(u).expect("url"), previous, false);
    assert_eq!(check("https://news.example/a", 1), Ok(()));
    assert_eq!(check("http://news.example:8080/a", MAX_REDIRECTS), Ok(()));
    assert_eq!(
        check("https://news.example/a", MAX_REDIRECTS + 1),
        Err("too many redirects")
    );
    for bad in [
        "http://127.0.0.1/a",
        "http://[::1]/a",
        "http://10.0.0.1/a",
        "file:///etc/passwd",
        "ftp://news.example/a",
        "https://u:p@news.example/a",
        "https://news.example:22/a",
    ] {
        assert_eq!(check(bad, 1), Err("redirect target not allowed"), "{bad}");
    }
}

#[test]
fn decodes_the_declared_charset() {
    // "Žluťoučký" in windows-1250.
    let cp1250 = [0x8E, 0x6C, 0x75, 0x9D, 0x6F, 0x75, 0xE8, 0x6B, 0xFD];
    assert_eq!(
        decode(&cp1250, Some("text/html; charset=\"windows-1250\"")),
        "Žluťoučký"
    );
    assert_eq!(decode("čau".as_bytes(), Some("text/html")), "čau");
    assert_eq!(decode("čau".as_bytes(), None), "čau");
    assert_eq!(
        decode(&[0xFF], Some("text/html; charset=bogus")),
        "\u{FFFD}"
    );
}

#[test]
fn errors_are_short_fixed_texts() {
    assert_eq!(FetchError::Status(500).to_string(), "HTTP 500");
    assert_eq!(
        FetchError::TooLarge(Target::Feed.max_bytes()).to_string(),
        "response larger than 5 MiB"
    );
    assert_eq!(FetchError::Timeout.to_string(), "timed out");
}

#[tokio::test]
async fn refuses_disallowed_urls_before_connecting() {
    let f = Fetcher::new(false).expect("client");
    for url in [
        "http://127.0.0.1:1/feed",
        "file:///etc/passwd",
        "https://u:p@example.com/",
        "https://example.com:6379/",
        "not a url",
    ] {
        assert_eq!(
            f.get(
                url,
                Target::Feed,
                Conditional::default(),
                Headers::default()
            )
            .await
            .err(),
            Some(FetchError::Refused),
            "{url}"
        );
    }
    assert_eq!(
        f.get(
            "http://localhost/feed",
            Target::Feed,
            Conditional::default(),
            Headers::default()
        )
        .await
        .err(),
        Some(FetchError::PrivateAddress)
    );
}

#[test]
fn markdown_variants_are_recognised() {
    let url = |u: &str| Url::parse(u).expect("url");
    let md = url("https://a.example/p.md");
    for ct in [
        "text/markdown",
        "text/x-markdown; charset=utf-8",
        "TEXT/PLAIN",
    ] {
        assert!(is_markdown_variant(Some(ct), &md), "{ct}");
    }
    assert!(is_markdown_variant(
        Some("text/markdown"),
        &url("https://a.example/p")
    ));
    // `text/plain` only from a `.md` URL (a redirect may land elsewhere).
    assert!(!is_markdown_variant(
        Some("text/plain"),
        &url("https://a.example/p.txt")
    ));
    for ct in [None, Some("text/html"), Some("application/octet-stream")] {
        assert!(!is_markdown_variant(ct, &md), "{ct:?}");
    }
}

#[test]
fn only_a_pdf_article_may_be_larger() {
    const MIB: usize = 1024 * 1024;
    assert_eq!(Target::Article.cap(b"%PDF-1.7"), PDF_MAX_BYTES);
    assert_eq!(Target::Article.cap(b"<html>"), 5 * MIB);
    assert_eq!(Target::Article.cap(b"%PD"), 5 * MIB);
    assert_eq!(Target::Feed.cap(b"%PDF-1.7"), 5 * MIB);
    assert_eq!(Target::Media.cap(b"%PDF-1.7"), 5 * MIB);
    assert_eq!(Target::Attachment.cap(b"anything"), PDF_MAX_BYTES);
}
