//! Attacker-controlled HTML (feed summaries, article pages) → markdown.
//!
//! Always sanitized first (ammonia's allow-list): no scripts, styles, frames,
//! objects or event handlers survive, link and image URLs keep only
//! `http` / `https` / `mailto` (relative ones are resolved against the page,
//! or dropped without one). The sanitized HTML is then converted by `htmd`.
//! The markdown is stored raw; the UI renders and sanitizes it again.

use std::collections::HashSet;

use ammonia::UrlRelative;
use url::Url;

/// Elements removed together with their content (ammonia keeps the text of
/// other disallowed elements).
const DROP_WITH_CONTENT: &[&str] = &[
    "script", "style", "iframe", "noscript", "object", "embed", "template", "svg", "math",
    "canvas", "frameset", "frame",
];

/// `html` reduced to the allow-listed tags and safe URLs.
pub fn sanitize(html: &str, base: Option<&Url>) -> String {
    let mut b = ammonia::Builder::default();
    b.url_schemes(HashSet::from(["http", "https", "mailto"]))
        .clean_content_tags(DROP_WITH_CONTENT.iter().copied().collect())
        .link_rel(None);
    match base {
        Some(u) => b.url_relative(UrlRelative::RewriteWithBase(u.clone())),
        None => b.url_relative(UrlRelative::Deny),
    };
    b.clean(html).to_string()
}

/// Sanitized `html` as markdown (empty when nothing readable is left).
pub fn to_markdown(html: &str, base: Option<&Url>) -> String {
    let clean = sanitize(html, base);
    // The converter only fails on I/O of its writer, which is a String here.
    htmd::convert(&clean).unwrap_or_default().trim().to_string()
}

/// Plain text in one line: whitespace runs collapsed (titles).
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most `max` characters; a cut text ends with `…` (counted).
pub fn cut_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{keep}…")
}

/// Appended to an article cut at the size cap.
pub const TRUNCATED: &str = "\n\n*[Article truncated]*";

/// At most `max` bytes (a char boundary), with [`TRUNCATED`] when cut.
pub fn cut_bytes(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mut end = max.saturating_sub(TRUNCATED.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{TRUNCATED}", &text[..end])
}

/// The main content of an article page (readability) as markdown, at most
/// `max` bytes; `Err` with a short reason when nothing readable is found.
pub fn article_markdown(html: &str, url: &Url, max: usize) -> Result<String, &'static str> {
    let mut reader = dom_smoothie::Readability::new(html, Some(url.as_str()), None)
        .map_err(|_| "unreadable page")?;
    let article = reader.parse().map_err(|_| "no readable content")?;
    let md = to_markdown(&article.content, Some(url));
    if md.is_empty() {
        return Err("no readable content");
    }
    Ok(cut_bytes(md, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://news.example/a/page.html").expect("url")
    }

    #[test]
    fn strips_active_content() {
        let html = r#"<p onclick="steal()">Hi <b>there</b></p>
            <script>alert(1)</script><style>p{}</style>
            <iframe src="https://evil.example">inner</iframe>
            <img src="x" onerror="alert(2)"><a href="javascript:alert(3)">js</a>
            <object data="x.swf">obj</object><form action="/x"><input name="q"></form>"#;
        let md = to_markdown(html, Some(&base()));
        for bad in [
            "alert",
            "steal",
            "onclick",
            "onerror",
            "iframe",
            "inner",
            "javascript",
            "<script",
            "obj",
            "<input",
        ] {
            assert!(!md.contains(bad), "{bad} in {md}");
        }
        assert!(md.contains("Hi **there**"), "{md}");
        assert!(md.contains("js"), "{md}");
    }

    #[test]
    fn filters_link_schemes_and_resolves_relative_links() {
        let html = r#"<a href="/b">rel</a> <a href="https://x.example/">abs</a>
            <a href="mailto:a@x.example">mail</a> <a href="data:text/html,x">data</a>
            <a href="file:///etc/passwd">file</a> <img src="data:image/png;base64,AA" alt="pix">"#;
        let md = to_markdown(html, Some(&base()));
        assert!(md.contains("[rel](https://news.example/b)"), "{md}");
        assert!(md.contains("[abs](https://x.example/)"), "{md}");
        assert!(md.contains("[mail](mailto:a@x.example)"), "{md}");
        for bad in ["data:", "file:", "passwd"] {
            assert!(!md.contains(bad), "{bad} in {md}");
        }
        // Without a base, a relative link has no target.
        assert!(!to_markdown(r#"<a href="/b">rel</a>"#, None).contains("/b"));
    }

    #[test]
    fn markdown_conversion() {
        let md = to_markdown(
            "<h2>Title</h2><p>One <em>two</em></p><ul><li>a</li><li>b</li></ul>",
            None,
        );
        assert!(md.contains("## Title"), "{md}");
        assert!(md.contains("One *two*") || md.contains("One _two_"), "{md}");
        assert!(md.contains("a") && md.contains("b"), "{md}");
        assert_eq!(to_markdown("<script>x</script>", None), "");
        // Escaped markup in the text stays text: no raw HTML, no link syntax.
        let md = to_markdown(
            "<p>&lt;script&gt;x&lt;/script&gt; [y](javascript:z)</p>",
            None,
        );
        assert_eq!(md, r"\<script>x\</script> \[y\](javascript:z)");
    }

    #[test]
    fn cuts() {
        assert_eq!(cut_chars("abcdef", 3), "ab…");
        assert_eq!(cut_chars("abc", 3), "abc");
        assert_eq!(cut_chars("žluť", 2), "ž…");
        assert_eq!(one_line("  a \n\t b  "), "a b");
        let long = "ž".repeat(100);
        let cut = cut_bytes(long.clone(), 60);
        assert!(cut.len() <= 60 && cut.ends_with(TRUNCATED), "{cut}");
        assert_eq!(cut_bytes("short".into(), 60), "short");
    }

    #[test]
    fn extracts_the_article() {
        let para =
            "This is a long paragraph of the article body with enough words to count. ".repeat(12);
        let html = format!(
            "<html><head><title>T</title></head><body><nav><a href='/'>Home</a></nav>\
             <article><h1>Headline</h1><p>{para}</p><p>{para} <a href='/more'>more</a></p>\
             <script>evil()</script></article><footer>Footer junk</footer></body></html>"
        );
        let md = article_markdown(&html, &base(), 1024 * 1024).expect("article");
        assert!(md.contains("long paragraph"), "{md}");
        assert!(md.contains("https://news.example/more"), "{md}");
        assert!(!md.contains("evil"), "{md}");
        let cut = article_markdown(&html, &base(), 200).expect("article");
        assert!(cut.len() <= 200 && cut.ends_with(TRUNCATED));
        assert!(article_markdown("<html><body></body></html>", &base(), 1024).is_err());
    }
}
