use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::*;

mod amplification;
mod fixtures;
mod gfm;
mod html;
mod lists;
mod markdown;
mod props;
mod select;

pub fn base() -> Url {
    Url::parse("https://news.example/a/page.html").expect("url")
}

/// `html` converted with the default limits against [`base`].
pub fn md(html: &str) -> String {
    let out = convert(
        html,
        Format::Html,
        Some(&base()),
        &Limits::default(),
        &Filter::default(),
    );
    assert_safe(&out.markdown);
    out.markdown
}

/// The output invariants, checked by an independent markdown parser: no raw
/// HTML (inline or block), no unescaped `<` in text, only http / https /
/// mailto link and image targets (images http / https), no CR or NUL.
pub fn assert_safe(md: &str) {
    assert!(!md.contains(['\r', '\0']), "CR or NUL in {md:?}");
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut in_block = false;
    for (event, range) in Parser::new_ext(md, opts).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_block = true,
            Event::End(TagEnd::CodeBlock) => in_block = false,
            // Outside code, every `<` is an escaped one.
            Event::Text(_) if !in_block => {
                let src = md.get(range.clone()).unwrap_or_default();
                for (i, _) in src.match_indices('<') {
                    let before = (range.start + i).checked_sub(1);
                    let escaped = before.and_then(|b| md.as_bytes().get(b)) == Some(&b'\\');
                    assert!(escaped, "raw `<` at {range:?} in {md:?}");
                }
            }
            Event::Html(h) | Event::InlineHtml(h) => panic!("raw HTML {h:?} in {md:?}"),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let ok = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|s| dest_url.starts_with(s));
                assert!(ok, "link {dest_url:?} in {md:?}");
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let ok = ["http://", "https://"]
                    .iter()
                    .any(|s| dest_url.starts_with(s));
                assert!(ok, "image {dest_url:?} in {md:?}");
            }
            _ => {}
        }
    }
}

#[test]
fn input_is_cut_at_a_char_boundary() {
    assert_eq!(head("žž", 3), "ž");
    assert_eq!(head("ab", 9), "ab");
    let limits = Limits {
        input_bytes: 3,
        ..Limits::default()
    };
    let out = convert("žžž", Format::Text, None, &limits, &Filter::default());
    assert_eq!(out.markdown, "ž");
    assert!(out.truncated);
    assert!(!convert("ž", Format::Text, None, &limits, &Filter::default()).truncated);
}

#[test]
fn plain_text_of_html() {
    let p = |h: &str| plain_text(h, &Limits::default());
    assert_eq!(
        p("<b>Big</b>&amp;<i>small</i> &lt;tag&gt; [x](y) *z*"),
        "Big&small <tag> [x](y) *z*"
    );
    assert_eq!(p("<p>a</p><p>b</p>c<br>d"), "a b c d");
    assert_eq!(
        p("x<script>if (a<b) y()</script><style>p{}</style> z"),
        "x z"
    );
    assert_eq!(p("a<svg><text>no</text></svg>b<title>t</title>"), "ab");
    assert_eq!(p("  \n "), "");
    // Unclosed raw text swallows the rest, as in a browser.
    assert_eq!(p("a<script>b"), "a");
    let limits = Limits {
        output_bytes: 5,
        ..Limits::default()
    };
    assert_eq!(plain_text("abc def ghi", &limits), "abc d");
}

#[test]
fn plain_text_input() {
    let text = |t: &str| {
        convert(
            t,
            Format::Text,
            None,
            &Limits::default(),
            &Filter::default(),
        )
        .markdown
    };
    let md = text("One <b>\nline two\r\n\n\n  Para & two &amp;  \n\n");
    assert_eq!(md, "One \\<b\\>\\\nline two\n\nPara & two \\&amp;");
    assert_safe(&md);
    assert_eq!(text("\n \n"), "");
    assert_eq!(text("[c](javascript:x) # no"), r"\[c\](javascript:x) # no");
    assert_eq!(text("# a\n- b\n1. c"), "\\# a\\\n\\- b\\\n1\\. c");
}

#[test]
fn stats_count_text() {
    let out = convert(
        "<p>a  b</p>\n\n<p>c &amp; <b>d</b></p>",
        Format::Html,
        None,
        &Limits::default(),
        &Filter::default(),
    );
    assert_eq!(out.stats.text_chars, 8, "{:?}", out.markdown);
    assert!(out.stats.tokens > 5);
    assert!(!out.truncated);
}
