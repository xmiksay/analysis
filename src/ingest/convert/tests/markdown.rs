//! Markdown input: re-emitted through the same emitter, raw HTML dropped.

use super::*;

fn from_md(input: &str) -> String {
    let out = convert(
        input,
        Format::Markdown,
        Some(&base()),
        &Limits::default(),
        &Filter::default(),
    );
    assert_safe(&out.markdown);
    out.markdown
}

#[test]
fn constructs_are_re_emitted() {
    assert_eq!(
        from_md(
            "# Head\n\nText *em* __strong__ ``co`de``\n\n> quote\n> > deeper\n\n---\n\n1. a\n2. b\n   - c"
        ),
        "# Head\n\nText *em* **strong** ``co`de``\n\n> quote\n>\n> > deeper\n\n---\n\n1. a\n2. b\n   - c"
    );
    assert_eq!(
        from_md("```rust\nlet a = `b`;\n<script>\n```\n\nline  \nbreak\nsoft"),
        "```\nlet a = `b`;\n<script>\n```\n\nline\\\nbreak soft"
    );
    assert_eq!(from_md("| A | B |\n|---|---|\n| 1 | 2 |"), "A | B\\\n1 | 2");
    // No definition lists: a soft break.
    assert_eq!(from_md("Term\n: def"), "Term : def");
}

#[test]
fn raw_html_is_dropped() {
    let out = from_md(
        "Text <script>alert(1)</script> <img src=x onerror=alert(2)> <b>bold</b>\n\n\
         <div>\n<p>block</p>\n</div>\n\nafter",
    );
    assert_eq!(out, "Text alert(1) bold\n\nafter");
}

#[test]
fn links_follow_the_same_rules() {
    assert_eq!(
        from_md(
            "[x](javascript:alert(3)) [ok](/rel) <https://a.example/> ![i](/p.png) ![d](data:x)"
        ),
        "x [ok](https://news.example/rel) [https\\://a.example/](https://a.example/) ![i](https://news.example/p.png) d"
    );
    assert_eq!(
        from_md("[a [*b*]](/x)"),
        "[a \\[*b*\\]](https://news.example/x)"
    );
    assert_eq!(from_md("[ref]\n\n[ref]: jav&#x61;script:x"), "ref");
}

#[test]
fn text_that_looks_like_markup_stays_text() {
    assert_eq!(from_md(r"\# not \*em\*"), r"\# not \*em\*");
    assert_eq!(from_md(r"1\. x"), r"1\. x");
    assert_eq!(from_md("a &lt;b&gt; &amp;amp;"), r"a \<b\> \&amp;");
}

#[test]
fn depth_limits_apply() {
    let limits = Limits {
        max_depth: 2,
        max_list_depth: 2,
        ..Limits::default()
    };
    let out = convert(
        "> > > > x",
        Format::Markdown,
        None,
        &limits,
        &Filter::default(),
    );
    assert_eq!(out.markdown, "> > x");
    let out = convert(
        "- a\n  - b\n    - c",
        Format::Markdown,
        None,
        &limits,
        &Filter::default(),
    );
    assert_eq!(out.markdown, "- a\n  - b\n\n    c");
}
