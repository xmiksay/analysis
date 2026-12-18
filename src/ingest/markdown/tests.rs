use super::*;

fn base() -> Url {
    Url::parse("https://news.example/a/page.html").expect("url")
}

/// The article markdown without a filter.
fn whole(text: &str, format: Format) -> Result<String, &'static str> {
    article_markdown(text, format, &base(), &Filter::default()).map(|(md, _)| md)
}

fn filter(include: &[&str], exclude: &[&str]) -> Filter {
    let parse = |s: &[&str]| {
        s.iter()
            .map(|s| convert::Selector::parse(s).expect("selector"))
            .collect()
    };
    Filter {
        include: parse(include),
        exclude: parse(exclude),
    }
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
    let md = whole(&html, Format::Html).expect("article");
    assert!(md.contains("long paragraph"), "{md}");
    assert!(md.contains("[more](https://news.example/more)"), "{md}");
    // The whole body, no content filtering; never the head.
    assert!(md.contains("Home") && md.contains("Footer"), "{md}");
    assert!(!md.contains("evil") && !md.starts_with('T'), "{md}");
    assert!(!md.contains(TRUNCATED));
    assert_eq!(
        whole("<html><body><script>x</script></body></html>", Format::Html),
        Err("no readable content")
    );
    let md = whole("# A\n\n**b**", Format::Markdown).expect("md");
    assert_eq!(md, "# A\n\n**b**");
}

#[test]
fn filtered_articles() {
    let html = "<nav>Menu</nav><article><p>Body <span class=ad>Ad</span></p></article>\
                <footer>Foot</footer>";
    let f = filter(&["article"], &[".ad"]);
    let (md, note) = article_markdown(html, Format::Html, &base(), &f).expect("article");
    assert_eq!((md.as_str(), note), ("Body", None));
    // No match: the whole page, still without the excluded elements, and a note.
    let f = filter(&["main"], &[".ad", "nav"]);
    let (md, note) = article_markdown(html, Format::Html, &base(), &f).expect("article");
    assert_eq!(md, "Body\n\nFoot");
    assert_eq!(note, Some(INCLUDE_MISSED));
    // An include matching only empty elements (a script-rendered shell) is a
    // miss too: the whole page, not "no readable content".
    let shell = "<div class=post></div><noscript>Read the story here.</noscript>";
    let f = filter(&[".post"], &[]);
    let (md, note) = article_markdown(shell, Format::Html, &base(), &f).expect("article");
    assert_eq!(
        (md.as_str(), note),
        ("Read the story here.", Some(INCLUDE_MISSED))
    );
    // Markdown is never filtered.
    let f = filter(&["main"], &[".ad", "nav"]);
    let (md, note) = article_markdown("# A", Format::Markdown, &base(), &f).expect("md");
    assert_eq!((md.as_str(), note), ("# A", None));
    // Feed content: the text length of the filtered article.
    let a = article(html, Format::Html, &base(), 1024, &filter(&["footer"], &[]));
    assert_eq!((a.markdown.as_str(), a.text_chars), ("Foot", 4));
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
        let md = whole(&page, format).expect("article");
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
