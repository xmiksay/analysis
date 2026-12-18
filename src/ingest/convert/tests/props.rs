//! Property tests over random HTML-ish and markdown-ish input: the output
//! fits its limit, holds the invariants ([`assert_safe`]) and nothing panics.

use proptest::prelude::*;

use super::*;

pub const HTML_PIECES: &[&str] = &[
    "<p>",
    "</p>",
    "<div>",
    "</div>",
    "<b>",
    "</b>",
    "<i>",
    "</i>",
    "<em>",
    "<strong>",
    "<a href=/x>",
    "<a href='javascript:x'>",
    "<a href=mailto:a@b.c>",
    "</a>",
    "<img src=/i alt=x>",
    "<img src=data:x alt=[y]>",
    "<code>",
    "</code>",
    "<pre>",
    "</pre>",
    "<ul>",
    "<ol start=7>",
    "</ul>",
    "</ol>",
    "<li>",
    "</li>",
    "<blockquote>",
    "</blockquote>",
    "<h1>",
    "<h3>",
    "</h1>",
    "<table>",
    "<tr>",
    "<td>",
    "<th>",
    "</td>",
    "</table>",
    "<br>",
    "<hr>",
    "<script>",
    "</script>",
    "<style>",
    "<title>",
    "</title>",
    "<svg>",
    "</svg>",
    "<textarea>",
    "<plaintext>",
    "<xmp>",
    "</xmp>",
    "<!--",
    "-->",
    "&lt;",
    "&gt;",
    "&amp;",
    "&#x6a;",
    "<",
    ">",
    "`",
    "``",
    "```",
    "*",
    "_",
    "[",
    "]",
    "(",
    ")",
    "!",
    "#",
    "-",
    "1.",
    "|",
    "\\",
    "\n",
    " ",
    "  ",
    "<dl><dt>",
    "<dd>",
    "\r",
    "\r\n",
    "&#13;",
    "&#0;",
    "://",
    "http://a.b",
    "ftp://",
    "www.",
    "xmpp:",
    "a@b.c",
    ":--",
    "|",
    "<div class=x>",
    "<p id=y>",
    "<span class='x z' data-k=v>",
    "<section>",
    "</section>",
];

/// Selectors the generated HTML can match (and some it cannot).
const SELECTORS: &[&str] = &[
    "p",
    "div",
    ".x",
    "#y",
    "div > p",
    "section b",
    "[data-k=v]",
    "*",
    "li > a[href]",
    "table td",
    "main",
];

pub const MD_PIECES: &[&str] = &[
    "# ",
    "## ",
    "> ",
    "- ",
    "* ",
    "1. ",
    "```",
    "~~~",
    "`",
    "**",
    "*",
    "_",
    "[",
    "](",
    ")",
    "](/x)",
    "](javascript:x)",
    "![",
    "<b>",
    "</b>",
    "<script>",
    "<div>\n",
    "\n",
    "\n\n",
    "    ",
    "|",
    "|---|",
    "---",
    "\\",
    "&lt;",
    "&#x6a;",
    "<http://a.b/>",
    "<javascript:x>",
    "[r]: /y\n",
    "text",
    " ",
    "\r",
    "\r\n",
    "\0",
    "&#13;",
    "://",
    "http://a.b",
    "ftp://",
    "www.",
    "xmpp:",
    "a@b.c",
    ":--",
    "| a |",
];

pub fn input(pieces: &'static [&'static str]) -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        4 => prop::sample::select(pieces).prop_map(str::to_string),
        1 => "[a-zA-Z0-9 <>&;#/=\"'\\\\`*_\\[\\]!|.\n-]{0,12}",
    ];
    prop::collection::vec(piece, 0..120).prop_map(|v| v.concat())
}

fn filter() -> impl Strategy<Value = Filter> {
    let some = || prop::sample::subsequence(SELECTORS, 0..4);
    (some(), some()).prop_map(|(i, e)| super::select::filter(&i, &e))
}

fn check(
    input: &str,
    format: Format,
    output_bytes: usize,
    depth: usize,
    filter: &Filter,
) -> Result<(), TestCaseError> {
    let limits = Limits {
        output_bytes,
        max_depth: depth,
        max_list_depth: depth / 2,
        ..Limits::default()
    };
    let out = convert(input, format, Some(&base()), &limits, filter);
    prop_assert!(
        out.markdown.len() <= output_bytes,
        "{} > {output_bytes}",
        out.markdown.len()
    );
    assert_safe(&out.markdown);
    let plain = plain_text(input, &limits);
    prop_assert!(plain.len() <= output_bytes);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn html_output_is_safe_and_bounded(
        html in input(HTML_PIECES),
        output_bytes in prop_oneof![0usize..64, Just(1 << 20)],
        depth in 0usize..12,
        filter in filter(),
    ) {
        check(&html, Format::Html, output_bytes, depth, &filter)?;
    }

    #[test]
    fn markdown_output_is_safe_and_bounded(
        md in input(MD_PIECES),
        output_bytes in prop_oneof![0usize..64, Just(1 << 20)],
        depth in 0usize..12,
    ) {
        check(&md, Format::Markdown, output_bytes, depth, &Filter::default())?;
        check(&md, Format::Text, output_bytes, depth, &Filter::default())?;
    }
}
