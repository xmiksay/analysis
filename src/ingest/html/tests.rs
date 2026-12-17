use std::time::{Duration, Instant};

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
fn plain_text_is_escaped() {
    let md = text_to_markdown(r#"<img src=x onerror="alert(1)"> [c](javascript:alert(2))"#);
    // Every `<` escaped: text, not an HTML tag.
    assert_eq!(md.matches('<').count(), md.matches(r"\<").count(), "{md}");
    assert!(md.contains(r"\<img"), "{md}");
    assert!(md.contains(r"\[c\]"), "{md}");
}

#[test]
fn a_bare_pre_is_a_fenced_block() {
    let md = to_markdown(
        "<p>x</p><pre>raw &lt;img onerror=1&gt;\n```\n</pre><span>in<pre>&lt;b&gt;</pre></span>",
        None,
    );
    // Markup-like text only inside code fences (a longer fence around ```).
    let blocks = ["````\nraw <img onerror=1>\n```\n````", "```\n<b>\n```"];
    let mut outside = md.clone();
    for b in blocks {
        assert!(md.contains(b), "{md}");
        outside = outside.replace(b, "");
    }
    assert!(!outside.contains('<'), "{md}");
}

#[test]
fn markdown_is_re_rendered() {
    let md = markdown_to_markdown(
        "# Head\n\nText <script>alert(1)</script> <img src=x onerror=alert(2)>\n\n\
         [x](javascript:alert(3)) [ok](/rel) <b>bold</b>",
        Some(&base()),
    );
    for bad in ["script", "alert", "onerror", "javascript", "<b>"] {
        assert!(!md.contains(bad), "{bad} in {md}");
    }
    assert!(md.contains("# Head"), "{md}");
    assert!(md.contains("[ok](https://news.example/rel)"), "{md}");
    assert!(md.contains("**bold**"), "{md}");
}

#[test]
fn deep_nesting_neither_crashes_nor_stalls() {
    for n in [10_000, 100_000] {
        let start = Instant::now();
        let html = format!(
            "{}deep text{}",
            "<div><b>".repeat(n),
            "</b></div>".repeat(n)
        );
        assert!(to_markdown(&html, None).contains("deep text"));
        let html = format!("<p>{}deep</p>", "<span>".repeat(n));
        assert!(to_markdown(&html, None).contains("deep"));
        let md = format!("{}deep", "> ".repeat(n));
        assert!(markdown_to_markdown(&md, None).contains("deep"));
        let md = format!("{}deep", "* ".repeat(n));
        assert!(markdown_to_markdown(&md, None).contains("deep"));
        assert!(
            // Unoptimized build, parallel tests: still far from quadratic.
            start.elapsed() < Duration::from_secs(30),
            "{n}: {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn pathological_but_bounded_input_is_fast() {
    // Misnested formatting elements with distinct attributes (the tree
    // builder's reconstruction and adoption agency), 64 KiB of them.
    let mut html = String::new();
    let mut i = 0;
    while html.len() < 64 * 1024 {
        html += &format!("<b id={i}><i id={i}><p>x</b>");
        i += 1;
    }
    let start = Instant::now();
    to_markdown(&html, None);
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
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
    assert_eq!(head("žž", 3), "ž");
}

#[test]
fn markdown_cuts_drop_partial_constructs() {
    assert_eq!(cut_markdown("abc", 3), "abc");
    assert_eq!(
        cut_markdown("see [the link](https://x.example/a)", 20),
        "see…"
    );
    assert_eq!(
        cut_markdown("see ![img](https://x.example/a) more", 12),
        "see…"
    );
    assert_eq!(
        cut_markdown("[a](https://x.example/) and [bcd", 31),
        "[a](https://x.example/) and…"
    );
    assert_eq!(cut_markdown(r"a \[b\] c", 4), "a…");
    assert_eq!(cut_markdown(r"ab \* cd", 5), "ab…");
    assert_eq!(cut_markdown(r"ab \\ cd", 6), r"ab \\…");
}

#[test]
fn whole_articles() {
    let para = "This is a long paragraph of the article body. ".repeat(12);
    let html = format!(
        "<html><head><title>T</title></head><body><nav><a href='/'>Home</a></nav>\
         <article><h1>Headline</h1><p>{para}</p><p>{para} <a href='/more'>more</a></p>\
         <script>evil()</script></article><footer>Footer</footer></body></html>"
    );
    let md = article_markdown(&html, Format::Html, &base(), 1024 * 1024).expect("article");
    assert!(md.contains("long paragraph"), "{md}");
    assert!(md.contains("https://news.example/more"), "{md}");
    // The whole body, no content filtering; never the head.
    assert!(md.contains("Home") && md.contains("Footer"), "{md}");
    assert!(!md.contains("evil") && !md.starts_with('T'), "{md}");
    let cut = article_markdown(&html, Format::Html, &base(), 200).expect("article");
    assert!(cut.len() <= 200 && cut.ends_with(TRUNCATED));
    assert!(article_markdown("<html><body></body></html>", Format::Html, &base(), 1024).is_err());
    let md = article_markdown("# A\n\n**b**", Format::Markdown, &base(), 1024).expect("md");
    assert_eq!(md, "# A\n\n**b**");
}

#[test]
fn markdown_cuts_skip_code_spans() {
    // A `[` inside a code span is text, not an open link.
    assert_eq!(
        cut_markdown("see `a[0]` and more text", 20),
        "see `a[0]` and more…"
    );
    assert_eq!(
        cut_markdown("x ``b`[c`` [d](https://x.example/) tail", 36),
        "x ``b`[c`` [d](https://x.example/)…"
    );
    // A cut inside a code span drops the unclosed span.
    assert_eq!(cut_markdown("see `code [here` end", 14), "see…");
    assert_eq!(cut_markdown("a ![i](u) `bcd", 12), "a ![i](u)…");
    // An escaped backtick opens nothing.
    assert_eq!(cut_markdown(r"a \` b [cde", 9), r"a \` b…");
}

#[test]
fn plain_text_keeps_paragraphs() {
    let md = text_to_markdown("One <b>\nline two\r\n\n\n  Para & two  \n\n");
    assert_eq!(md.matches("\n\n").count(), 1, "{md}");
    let (first, second) = md.split_once("\n\n").expect("two paragraphs");
    assert!(
        first.starts_with(r"One \<b>") && first.ends_with("line two"),
        "{md}"
    );
    // A single newline is a hard line break, not a space.
    assert!(
        first.contains("\\<b>  \n") || first.contains("\\<b>\\\n"),
        "{md}"
    );
    assert_eq!(second, r"Para \& two");
    assert_eq!(text_to_markdown("\n \n"), "");
}

#[test]
fn article_input_is_capped_before_conversion() {
    let page = format!(
        "<p>{}</p><p>beyond the cap</p>",
        "word ".repeat(ARTICLE_INPUT_MAX / 5)
    );
    assert!(page.len() > ARTICLE_INPUT_MAX);
    for format in [Format::Html, Format::Markdown] {
        let md = article_markdown(&page, format, &base(), usize::MAX).expect("article");
        assert!(md.contains("word") && !md.contains("beyond"), "{format:?}");
    }
    assert_eq!(
        head(&"ž".repeat(ARTICLE_INPUT_MAX), ARTICLE_INPUT_MAX + 1).len(),
        ARTICLE_INPUT_MAX
    );
}

#[test]
fn deep_blockquotes_at_the_input_cap_are_fast() {
    let forms = [
        // One quote 1 M levels deep (its text beyond the cap), 2 MiB of
        // 100-level quotes (renders to ~27 MB of HTML before its cap).
        "> ".repeat(ARTICLE_INPUT_MAX / 2 - 2) + "deep",
        format!("{}x\n\n", "> ".repeat(100)).repeat(ARTICLE_INPUT_MAX / 203 + 1),
    ];
    for md in forms {
        assert!(md.len() >= ARTICLE_INPUT_MAX);
        let start = Instant::now();
        let out = article_markdown(&md, Format::Markdown, &base(), 1024 * 1024);
        // The first has no text within the cap: nothing readable.
        let size_ok = out.as_ref().map_or(true, |s| s.len() <= 1024 * 1024);
        assert!(size_ok, "{out:?}");
        // The processing timeout is 10 s (release); an unoptimized build under
        // a parallel test run is several times slower.
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "{:?}",
            start.elapsed()
        );
    }
}
