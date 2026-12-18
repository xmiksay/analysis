//! Selectors: parsing, streaming matching, include / exclude.

use super::*;

pub fn filter(include: &[&str], exclude: &[&str]) -> Filter {
    let parse = |s: &[&str]| {
        s.iter()
            .map(|s| Selector::parse(s).unwrap_or_else(|e| panic!("{s}: {e}")))
            .collect()
    };
    Filter {
        include: parse(include),
        exclude: parse(exclude),
    }
}

fn run(html: &str, include: &[&str], exclude: &[&str]) -> Output {
    let out = convert(
        html,
        Format::Html,
        Some(&base()),
        &Limits::default(),
        &filter(include, exclude),
    );
    assert_safe(&out.markdown);
    out
}

/// The markdown of `html` with only the elements matching `sel` kept.
fn only(html: &str, sel: &str) -> String {
    run(html, &[sel], &[]).markdown
}

#[test]
fn supported_forms_parse() {
    for s in [
        "article",
        "*",
        "ARTICLE",
        "#main",
        ".a.b",
        "div#x.y",
        "[data-x]",
        "[ data-x = v ]",
        "a[href='/x']",
        "a[href=\"a b\"]",
        "a[href='']",
        "div > p",
        "div>p",
        "main  article   p",
        "body > * .c",
        " nav ",
        "x-custom-tag",
        ".č",
        "[a][b=c].d#e",
    ] {
        assert!(Selector::parse(s).is_ok(), "{s}");
    }
}

#[test]
fn unsupported_forms_are_refused() {
    let long = "a".repeat(201);
    let deep = vec!["a"; 17].join(" ");
    let parts = ".a".repeat(33);
    for s in [
        "",
        "  ",
        "a, b",
        "a + b",
        "a ~ b",
        "a:hover",
        "::before",
        "a >",
        "> a",
        "a > > b",
        "[x",
        "[x=]",
        "[x='y]",
        "[x='y\nz']",
        "[=y]",
        "[x~=y]",
        "#",
        ".",
        "a.",
        "1a",
        "a b)",
        long.as_str(),
        deep.as_str(),
        parts.as_str(),
    ] {
        assert!(Selector::parse(s).is_err(), "{s:?}");
    }
    assert!(Selector::parse(&vec!["a"; 16].join(" ")).is_ok());
    assert!(Selector::parse(&".a".repeat(32)).is_ok());
}

#[test]
fn descendant_and_child() {
    let html = "<div class=x><section><p>deep</p></section><p>near</p></div><p>out</p>";
    assert_eq!(only(html, ".x p"), "deep\n\nnear");
    assert_eq!(only(html, ".x > p"), "near");
    assert_eq!(only(html, "div > section > p"), "deep");
    assert_eq!(only(html, "div > p"), "near");
    // Not a child of `section`'s parent directly: a mixed chain.
    let html = "<a1><b1><c1><d1>x</d1></c1></b1></a1><a1><c1><d1>y</d1></c1></a1>";
    assert_eq!(only(html, "a1 > b1 d1"), "x");
    assert_eq!(only(html, "a1 > c1 > d1"), "y");
    assert_eq!(only(html, "a1 c1 > d1"), "x\n\ny");
    // `*` and a descendant of itself.
    assert_eq!(only("<i1><i1><i1>z</i1></i1></i1>", "i1 > i1 > i1"), "z");
    assert_eq!(only("<p>a</p><div><p>b</p></div>", "* > p"), "b");
}

#[test]
fn ids_classes_and_attributes() {
    let html = "<div id=main class='story long'>A</div><div class='story'>B</div>\
                <div data-role=ad>C</div><div data-role>D</div><div title='x y'>E</div>";
    assert_eq!(only(html, "#main"), "A");
    assert_eq!(only(html, ".story"), "A\n\nB");
    assert_eq!(only(html, ".story.long"), "A");
    assert_eq!(only(html, "div.long#main"), "A");
    assert_eq!(only(html, "[data-role]"), "C\n\nD");
    assert_eq!(only(html, "[data-role=ad]"), "C");
    assert_eq!(only(html, "[title='x y']"), "E");
    // Tag and attribute names ignore case, values do not.
    assert_eq!(only("<DIV DATA-X=Y>a</DIV>", "div[data-x=Y]"), "a");
    assert_eq!(only("<div data-x=Y>a</div>b", "DIV[DATA-X=Y]"), "a");
    assert!(
        !run("<div class=A>a</div>", &[".a"], &[])
            .stats
            .include_matched
    );
    assert_eq!(only("<div id=X>a</div>", "#X"), "a");
}

#[test]
fn exclude_drops_and_wins() {
    let page = "<nav>Menu</nav><article><h1>T</h1><p>Body <span class=ad>Buy</span> end</p>\
                <img class=ad src=/i alt=pic><img src=/j alt=ok><br class=ad>x</article>\
                <footer>Foot</footer>";
    let out = run(page, &["article"], &["nav", "footer", ".ad"]);
    assert_eq!(
        out.markdown,
        "# T\n\nBody end\n\n![ok](https://news.example/j)x"
    );
    assert!(out.stats.include_matched);
    // Exclude alone: everything else stays.
    let out = run(page, &[], &["nav", "footer"]);
    assert!(out.markdown.starts_with("# T") && !out.markdown.contains("Foot"));
    // An element both included and excluded is excluded.
    let out = run("<main>a</main><p>b</p>", &["main"], &["main"]);
    assert!(!out.stats.include_matched);
    assert_eq!(out.markdown, "");
}

#[test]
fn nested_includes_are_not_repeated() {
    let html = "<p>x</p><div class=c>a<div class=c>b</div>c</div><span class=c>d</span>";
    assert_eq!(only(html, ".c"), "a\n\nb\n\nc\n\nd");
    // Two separate matches are separate paragraphs.
    assert_eq!(only("<b>1</b><i>x</i><b>2</b>", "b"), "**1**\n\n**2**");
}

#[test]
fn include_miss_is_reported() {
    let out = run("<p>a</p>", &["article"], &[]);
    assert!(!out.stats.include_matched);
    assert_eq!(out.markdown, "");
    let none = convert(
        "<p>a</p>",
        Format::Html,
        None,
        &Limits::default(),
        &Filter::default(),
    );
    assert!(none.stats.include_matched);
    // Markdown and text are never filtered.
    let f = filter(&["article"], &["p"]);
    let md = convert("a <p>b</p>", Format::Markdown, None, &Limits::default(), &f);
    assert!(md.stats.include_matched && md.markdown == "a b", "{md:?}");
}

#[test]
fn dropped_and_raw_text_elements_stay_dropped() {
    // Nothing inside a dropped element is matched or emitted.
    let html = "<script><article>no</article></script><template><article>no</article>\
                </template><article>yes</article>";
    assert_eq!(only(html, "article"), "yes");
    // An excluded raw-text element: its text never leaks.
    assert_eq!(run("<xmp>x</xmp>b", &[], &["xmp"]).markdown, "b");
    // Implied closings end an included element.
    assert_eq!(only("<p class=k>a<div>b</div>", ".k"), "a");
    // Lists outside the included element do not nest it.
    assert_eq!(
        only("<ul><li><div class=k><ul><li>x</ul></div></ul>", ".k"),
        "- x"
    );
    // Outside text, breaks and rules are not emitted.
    assert_eq!(
        only("a<br></br><hr><img src=/i alt=z><main>m</main>", "main"),
        "m"
    );
}

#[test]
fn nothing_matches_beyond_the_depth_limit() {
    let limits = Limits {
        max_depth: 3,
        ..Limits::default()
    };
    let f = filter(&["p"], &[]);
    let html = "<div><div><div><p>deep</p></div></div></div><p>top</p>";
    let out = convert(html, Format::Html, None, &limits, &f);
    assert_eq!(out.markdown, "top");
    let f = filter(&[], &["p"]);
    let out = convert(html, Format::Html, None, &limits, &f);
    assert_eq!(out.markdown, "deep");
}

#[test]
fn excluded_elements_end_implicitly() {
    for (html, exclude, want) in [
        (
            "<ul><li class=ad>Ad<li>Real item</ul><p>after</p>",
            "li.ad",
            "- Real item\n\nafter",
        ),
        (
            "<p class=promo>Promo<div>Article body</div><p>more</p>",
            ".promo",
            "Article body\n\nmore",
        ),
        ("<dl><dd class=x>a<dd>b</dl>", ".x", "b"),
        ("<table><tr><td class=x>a<td>b</table>", ".x", "b"),
        (
            "<h2 class=ad>Ad<h3>Title</h3>text",
            ".ad",
            "### Title\n\ntext",
        ),
        // Not an `li` of the excluded item's own nested list.
        (
            "<ul><li class=ad>Ad<ul><li>inner</ul><li>Real</ul>",
            ".ad",
            "- Real",
        ),
        // A `script` inside an excluded element is still dropped as a whole.
        (
            "<p class=ad>a<script>x<p>y</script><div>b</div>",
            ".ad",
            "b",
        ),
    ] {
        assert_eq!(run(html, &[], &[exclude]).markdown, want, "{html}");
    }
}

#[test]
fn an_empty_include_match_is_a_miss() {
    // A script-rendered shell: the included element has no text.
    let out = run(
        "<div class=post></div><p>noscript text</p>",
        &[".post"],
        &[],
    );
    assert!(!out.stats.include_matched);
    let out = run("<div class=post> <img src=/i> </div>", &[".post"], &[]);
    assert!(!out.stats.include_matched);
    // Text in any of the matches counts.
    let out = run(
        "<div class=post></div><div class=post>a</div>",
        &[".post"],
        &[],
    );
    assert!(out.stats.include_matched);
    assert_eq!(out.markdown, "a");
}

#[test]
fn excluded_content_is_not_closed_past_a_special_element() {
    let deep = format!(
        "<div class=d>{}ad{}more ad</div>ok",
        "<div>".repeat(70),
        "</div>".repeat(70)
    );
    for (html, want) in [
        // An `li` / `dd` nests inside the `section` (as in a browser).
        ("<ul><li><section class=d>ad<li>ad2</section>x</ul>", "- x"),
        ("<dl><dd><section class=d>ad<dd>ad2</section>x</dl>", "x"),
        // `</span>` closes nothing past the `section`.
        ("<span><section class=d>ad</span>more ad</section>ok", "ok"),
        // A formatting end tag never ends the excluded block above it.
        ("<b><section class=d>ad</b>more ad</section>ok", "**ok**"),
        // `</div>` does not close past a table cell, `</form>` and
        // `</body>` close nothing.
        (
            "<div><table><tr><td class=d>ad</div>more ad</table>ok",
            "ok",
        ),
        ("<form><div class=d>ad</form>more ad</div>ok", "ok"),
        ("<body><div class=d>ad</body>more ad", ""),
        // End tags of elements beyond the stack's capacity end those, never
        // the excluded ancestor.
        (deep.as_str(), "ok"),
    ] {
        assert_eq!(run(html, &[], &[".d"]).markdown, want, "{html}");
    }
}

#[test]
fn an_included_table_part_or_code_keeps_its_context() {
    for (html, want) in [
        ("<table><tr class=i><td>a<td>b</table>", "a | b"),
        (
            "<table><tbody class=i><tr><td>a<td>b<tr><td>c</table>",
            "a | b\\\nc",
        ),
        ("<pre><code class=i>x\n  y</code></pre>", "```\nx\n  y\n```"),
        (
            "<pre>x<span class=i>a\n  b</span></pre>",
            "```\na\n  b\n```",
        ),
        // A cell alone is its text.
        ("<table><tr><td>a<td class=i>b</table>", "b"),
    ] {
        assert_eq!(only(html, ".i"), want, "{html}");
    }
}
