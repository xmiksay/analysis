//! The output through a second, GFM renderer (comrak) with every extension a
//! careless client might enable — autolinks, tables, strikethrough — and raw
//! HTML **on**: only allow-listed tags and URL schemes may come out.

use proptest::prelude::*;

use super::props::{HTML_PIECES, MD_PIECES, input};
use super::*;

/// Tags the markdown may render to (no tables, no `del`).
const TAGS: &[&str] = &[
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "a",
    "img",
    "strong",
    "em",
    "code",
    "pre",
    "blockquote",
    "hr",
    "br",
];

fn gfm(md: &str) -> String {
    let mut opts = comrak::Options::default();
    opts.extension.autolink = true;
    opts.extension.table = true;
    opts.extension.strikethrough = true;
    opts.render.r#unsafe = true;
    comrak::markdown_to_html(md, &opts)
}

/// `md` rendered by comrak holds only [`TAGS`] and `href` / `src` with an
/// allowed scheme (comrak escapes text, so every `<` is a tag).
pub fn assert_gfm_safe(md: &str) {
    let html = gfm(md);
    for (i, _) in html.match_indices('<') {
        let rest = html.get(i + 1..).unwrap_or_default();
        let name: String = rest
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        assert!(
            TAGS.contains(&name.as_str()),
            "<{name} in {html:?} of {md:?}"
        );
    }
    for attr in ["href=\"", "src=\""] {
        for (i, _) in html.match_indices(attr) {
            let url = html.get(i + attr.len()..).unwrap_or_default();
            let ok = ["http://", "https://"]
                .iter()
                .chain(if attr == "href=\"" {
                    &["mailto:"][..]
                } else {
                    &[]
                })
                .any(|s| url.starts_with(s));
            assert!(ok, "{attr}{:.40} in {html:?} of {md:?}", url);
        }
    }
}

fn both(input: &str, format: Format) -> String {
    let out = convert(
        input,
        format,
        Some(&base()),
        &Limits::default(),
        &Filter::default(),
    );
    assert_safe(&out.markdown);
    assert_gfm_safe(&out.markdown);
    out.markdown
}

#[test]
fn a_carriage_return_never_ends_a_fence_line() {
    let html = |h: &str| both(h, Format::Html);
    assert_eq!(
        html("<blockquote><pre>a&#13;&lt;script&gt;x&lt;/script&gt;</pre></blockquote>"),
        "> ```\n> a\n> <script>x</script>\n> ```"
    );
    assert_eq!(
        html("<ul><li><pre>a&#13;<b>x</b>&lt;script&gt;y</pre></ul>"),
        "- ```\n  a\n  x<script>y\n  ```"
    );
    assert_eq!(
        html("<blockquote><listing>a&#13;&lt;script&gt;x</listing></blockquote>"),
        "> ```\n> a\n> <script>x\n> ```"
    );
    assert_eq!(
        html("<pre>a&#13;\nb&#13;&#13;c</pre>"),
        "```\na\nb\n\nc\n```"
    );
    assert_eq!(html("<p>a&#13;b <code>c&#13;d</code></p>"), "a b `c d`");
    assert_eq!(
        both("> ```\n> a\r<script>x</script>\n> ```", Format::Markdown),
        "> ```\n> a\n> <script>x</script>\n> ```"
    );
    assert_eq!(both("a\0b\r\nc\rd", Format::Text), "ab\\\nc\\\nd");
}

#[test]
fn no_gfm_autolink_from_text() {
    let html = |h: &str| both(h, Format::Html);
    // The code span would have joined the autolink.
    assert_eq!(
        html("<p>see http://a.b<code>x</code> y</p>"),
        "see http\\://a.b `x` y"
    );
    assert_eq!(html("see www.a.b<code>x</code>"), "see www\\.a.b `x`");
    // A `www.` link would take the `\\` of `\\<`: `<javascript:x>` autolinked.
    assert_eq!(
        both("www.a<javascript:x> WWW.b", Format::Text),
        "www\\.a\\<javascript:x\\> WWW\\.b"
    );
    assert_eq!(html("a<b><code>x</code></b>"), "a **`x`**");
    assert_eq!(html("<code>a</code><code>b</code>"), "`a` `b`");
    assert_eq!(
        both("ftp://evil.example/x javascript://x", Format::Text),
        "ftp\\://evil.example/x javascript\\://x"
    );
    assert_eq!(
        both("xmpp:a@b.c/x XMPP:a@b.c", Format::Text),
        "xmpp\\:a@b.c/x XMPP\\:a@b.c"
    );
    // A text run ending in `:` may continue with `//`.
    assert_eq!(html("<b>http:</b>//x"), "**http\\:**//x");
    assert_eq!(
        both("<http://a.b/><javascript:x>", Format::Markdown),
        "[http\\://a.b/](http://a.b/)javascript:x"
    );
}

#[test]
fn no_gfm_table_from_text() {
    assert_eq!(
        both("a | b\n|---|---|\nc", Format::Text),
        "a \\| b\\\n\\|---\\|---\\|\\\nc"
    );
    assert_eq!(both("a | b\n:-- | --", Format::Markdown), "a | b");
    assert_eq!(both("\\| a\n\\|--", Format::Markdown), "\\| a \\|--");
    // A row starting with an empty cell does not start with a bare `|`.
    assert_eq!(
        both("<table><tr><td><td>a<tr><td><td>--</table>", Format::Html),
        "\\| a\\\n\\| --"
    );
    assert_eq!(
        both(
            "<table><tr><td>a<td>b<tr><td>:--<td>--</table>",
            Format::Html
        ),
        "a | b\\\n\\:-- | --"
    );
}

fn cases() -> u32 {
    // `PROPTEST_CASES=100000 make test-unit` for a long run.
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases()))]

    #[test]
    fn gfm_renders_only_allowed_html(
        html in input(HTML_PIECES),
        md in input(MD_PIECES),
        output_bytes in prop_oneof![0usize..64, Just(1 << 20)],
    ) {
        let limits = Limits { output_bytes, ..Limits::default() };
        for (text, format) in [(&html, Format::Html), (&md, Format::Markdown), (&md, Format::Text)] {
            let out = convert(text, format, Some(&base()), &limits, &Filter::default());
            assert_gfm_safe(&out.markdown);
        }
    }
}
