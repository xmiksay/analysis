use super::*;

fn base() -> Url {
    Url::parse("https://news.example/a/page.html").expect("url")
}

#[test]
fn cuts() {
    assert_eq!(cut_chars("abcdef", 3), "ab…");
    assert_eq!(cut_chars("abc", 3), "abc");
    assert_eq!(cut_chars("žluť", 2), "ž…");
    assert_eq!(one_line("  a \n\t b  "), "a b");
}

#[test]
fn whole_articles() {
    let para = "This is a long paragraph of the article body. ".repeat(12);
    let html = format!(
        "<html><head><title>T</title></head><body><nav><a href='/'>Home</a></nav>\
         <article><h1>Headline</h1><p>{para}</p><p>{para} <a href='/more'>more</a></p>\
         <script>evil()</script></article><footer>Footer</footer></body></html>"
    );
    let md = article_markdown(&html, Format::Html, &base()).expect("article");
    assert!(md.contains("long paragraph"), "{md}");
    assert!(md.contains("[more](https://news.example/more)"), "{md}");
    // The whole body, no content filtering; never the head.
    assert!(md.contains("Home") && md.contains("Footer"), "{md}");
    assert!(!md.contains("evil") && !md.starts_with('T'), "{md}");
    assert!(!md.contains(TRUNCATED));
    assert_eq!(
        article_markdown(
            "<html><body><script>x</script></body></html>",
            Format::Html,
            &base()
        ),
        Err("no readable content")
    );
    let md = article_markdown("# A\n\n**b**", Format::Markdown, &base()).expect("md");
    assert_eq!(md, "# A\n\n**b**");
}

#[test]
fn article_input_is_capped_and_the_cut_marked() {
    // Plain paragraphs (markdown drops a raw HTML block).
    let page = format!(
        "{}\n\nbeyond the cap",
        "word ".repeat(ARTICLE_INPUT_MAX / 5)
    );
    assert!(page.len() > ARTICLE_INPUT_MAX);
    for format in [Format::Html, Format::Markdown, Format::Text] {
        let md = article_markdown(&page, format, &base()).expect("article");
        assert!(md.contains("word") && !md.contains("beyond"), "{format:?}");
        assert!(md.ends_with(TRUNCATED), "{format:?}");
        assert!(md.len() <= ARTICLE_MAX_BYTES, "{format:?}: {}", md.len());
    }
}

#[test]
fn summaries_fit_the_summary_limit() {
    let html = format!("<p>{}</p>", "ž".repeat(5000));
    let s = summary(&html, Format::Html, &base(), 64 * 1024);
    assert!(s.len() <= SUMMARY_MAX && s.ends_with('…'), "{}", s.len());
    let s = summary("<p>a <b>b</b></p>", Format::Html, &base(), 64 * 1024);
    assert_eq!(s, "a **b**");
    // A link cut short is dropped, never left open.
    let html = format!("{} <a href='/x'>{}</a>", "a".repeat(1990), "b".repeat(50));
    let s = summary(&html, Format::Html, &base(), 64 * 1024);
    assert_eq!(s, format!("{}…", "a".repeat(1990)));
    // After a closing fence: a paragraph of its own.
    let html = format!("<blockquote><pre>{}</pre></blockquote>", "c\n".repeat(2000));
    let s = summary(&html, Format::Html, &base(), 64 * 1024);
    assert!(
        s.len() <= SUMMARY_MAX && s.ends_with("\n> c\n> ```\n\n…"),
        "{s:?}"
    );
    assert!(ends_with_fence("x\n  ````") && !ends_with_fence("```x") && !ends_with_fence("``"));
}

#[test]
fn titles_are_plain_text() {
    assert_eq!(title("<b>A</b> &amp;  b", true, 1024), "A & b");
    assert_eq!(title("<b>A</b> &amp;  b", false, 1024), "<b>A</b> &amp; b");
    let long = "t".repeat(TITLE_MAX + 10);
    let t = title(&long, true, 64 * 1024);
    assert_eq!(t.chars().count(), TITLE_MAX);
    assert!(t.ends_with('…'));
}
