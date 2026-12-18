//! HTML constructs, escaping, raw text and limits.

use super::*;

#[test]
fn blocks_and_inline_markup() {
    assert_eq!(
        md("<h1>Title</h1><h3>Sub <i>it</i></h3><p>One <strong>two</strong> <em>three</em></p>"),
        "# Title\n\n### Sub *it*\n\nOne **two** *three*"
    );
    assert_eq!(md("<p>a<br>b<br></p><hr><p>c</p>"), "a\\\nb\n\n---\n\nc");
    assert_eq!(
        md("<div>a</div><section>b<article>c</article></section>d<span>e</span>"),
        "a\n\nb\n\nc\n\nde"
    );
    assert_eq!(md("<dl><dt>T<dd>D<dt>U</dl>"), "T\n\nD\n\nU");
    // Empty spans leave no trace; spaces stay outside the delimiters.
    assert_eq!(md("<p>a<b> </b>b<b> c </b>d</p>"), "a b **c** d");
    assert_eq!(md("<b><b>x</b></b>"), "**x**");
    // A span across blocks is closed and reopened.
    assert_eq!(md("<b><p>x</p><p>y</p></b>"), "**x**\n\n**y**");
    // Unknown tags are ignored, their text kept.
    assert_eq!(md("<foo>a</foo><u>b</u>"), "ab");
}

#[test]
fn lists() {
    assert_eq!(md("<ul><li>a<li>b</ul>"), "- a\n- b");
    assert_eq!(md("<ol start=9><li>a<li>b</ol>"), "9. a\n10. b");
    assert_eq!(
        md("<p>x</p><ul><li>a<ul><li>b</ul><li>c</ul>"),
        "x\n\n- a\n  - b\n- c"
    );
    assert_eq!(md("<ul><li><p>a</p><p>b</p></ul>"), "- a\n\n  b");
    assert_eq!(md("<ul><li>1. # x</ul>"), "- 1\\. # x");
    // A stray item is a paragraph; an empty one vanishes.
    assert_eq!(md("<li>a</li><ul><li></li><li>b</ul>"), "a\n\n- b");
}

#[test]
fn nested_lists_beyond_the_limit_are_flattened() {
    let deep = |n: usize| {
        let open: String = (0..n).map(|i| format!("<ul><li>t{i}")).collect();
        format!("{open}{}", "</li></ul>".repeat(n))
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    let md8 = md(&deep(8));
    assert!(md8.ends_with(&format!("\n{}- t7", " ".repeat(14))), "{md8}");
    let md12 = md(&deep(12));
    // Never indented deeper than the 8th level's content.
    assert!(md12.lines().all(|l| indent(l) <= 16), "{md12}");
    assert_eq!(md12.matches("- ").count(), 8, "{md12}");
    assert!(
        md12.ends_with(&format!("t10\n\n{}t11", " ".repeat(16))),
        "{md12}"
    );
}

#[test]
fn blockquotes_nest_up_to_the_depth() {
    assert_eq!(
        md("<blockquote><p>a</p><p>b</p><blockquote>c</blockquote></blockquote>d"),
        "> a\n>\n> b\n>\n> > c\n\nd"
    );
    let limits = Limits {
        max_depth: 3,
        ..Limits::default()
    };
    let html = format!("{}deep", "<blockquote>".repeat(10));
    let out = convert(&html, Format::Html, None, &limits, &Filter::default()).markdown;
    assert_eq!(out, "> > > deep");
}

#[test]
fn links_and_images() {
    assert_eq!(
        md(
            r#"<a href="/b">rel</a> <a href="https://x.example/p?q=(1)">abs</a> <a href="mailto:a@x.example">mail</a>"#
        ),
        r"[rel](https://news.example/b) [abs](https://x.example/p?q=\(1\)) [mail](mailto:a@x.example)"
    );
    for bad in [
        "javascript:alert(1)",
        "jav&#x61;script:alert(1)",
        " java\nscript:alert(1)",
        "data:text/html,x",
        "file:///etc/passwd",
        "vbscript:x",
    ] {
        let out = md(&format!(
            r#"<a href="{bad}">t</a><img src="{bad}" alt="i">"#
        ));
        assert_eq!(out, "ti", "{bad}");
    }
    // A nested link is text of the outer one.
    assert_eq!(
        md(r#"<a href="https://x.example/">a<a href="/c">b</a>c</a>"#),
        "[abc](https://x.example/)"
    );
    assert_eq!(
        md(r#"<a href="/x"><img src="/i.png" alt=" an  [img] "></a>"#),
        "[![an \\[img\\]](https://news.example/i.png)](https://news.example/x)"
    );
    assert_eq!(md(r#"<img src="mailto:x@y.z" alt="m">"#), "m");
    assert_eq!(
        md(r#"<a href="/x"></a><img src="/y">"#),
        "![](https://news.example/y)"
    );
    // Without a base, a relative URL has no target.
    let out = convert(
        r#"<a href="/b">rel</a>"#,
        Format::Html,
        None,
        &Limits::default(),
        &Filter::default(),
    );
    assert_eq!(out.markdown, "rel");
    // Characters that would end the destination are encoded.
    assert_eq!(
        md(r#"<a href="mailto:a b<c>|d">m</a>"#),
        "[m](mailto:a%20b%3Cc%3E%7Cd)"
    );
}

#[test]
fn code_spans_and_blocks() {
    assert_eq!(
        md("<p>run <code>a  <b>b</b>\n c</code> now</p>"),
        "run `a b c` now"
    );
    assert_eq!(md("<code>a`b</code>"), "``a`b``");
    assert_eq!(md("<code>`x</code>"), "`` `x ``");
    assert_eq!(md("<code> </code>x"), "x");
    assert_eq!(
        md("<pre>\nraw &lt;img onerror=1&gt;\n```\n  indented</pre>"),
        "````\nraw <img onerror=1>\n```\n  indented\n````"
    );
    assert_eq!(
        md("<pre><code class=x>a\n\nb</code></pre>"),
        "```\na\n\nb\n```"
    );
    assert_eq!(
        md("<blockquote><pre>a\nb</pre></blockquote>"),
        "> ```\n> a\n> b\n> ```"
    );
    assert_eq!(md("<ul><li><pre>a</pre></ul>"), "- ```\n  a\n  ```");
    assert_eq!(md("<xmp><b>x</b></xmp>"), "```\n<b>x</b>\n```");
}

#[test]
fn tables_are_rows_of_cells() {
    assert_eq!(
        md("<table><tr><th>A</th><th>B|C</th></tr><tr><td>1<td><td>3</td></tr></table>x"),
        "A | B\\|C\\\n1 | | 3\n\nx"
    );
    // Block structure inside a cell is flattened.
    assert_eq!(
        md(
            "<table><tr><td><p>a</p><ul><li>b</ul><h1>c</h1><table><tr><td>d</table></td><td>e</table>"
        ),
        "a b c d | e"
    );
}

#[test]
fn text_is_escaped() {
    assert_eq!(
        md(r"<p>\ ` * _ [ ] &lt; &gt; ! ~ a_b *c* | AT&amp;T &amp;amp; &amp;#1;</p>"),
        r"\\ \` \* \_ \[ \] \< \> \! \~ a\_b \*c\* \| AT\&T \&amp; \&#1;"
    );
    for (line, out) in [
        ("# h", r"\# h"),
        ("- a", r"\- a"),
        ("+ a", r"\+ a"),
        ("= a", r"\= a"),
        ("12. a", r"12\. a"),
        ("3) a", r"3\) a"),
        ("a # - 1.", "a # - 1."),
    ] {
        assert_eq!(md(&format!("<p>{line}</p>")), out, "{line}");
    }
    assert_eq!(md("<h2>C# #</h2>"), r"## C\# \#");
    assert_eq!(
        md("<p>&lt;script&gt;x&lt;/script&gt;</p>"),
        r"\<script\>x\</script\>"
    );
}

#[test]
fn dropped_elements_and_raw_text() {
    assert_eq!(md(r#"<script>"</div>"</script>x"#), "x");
    assert_eq!(
        md("<style>p{}</style><title>T &amp; <b>t</b></title>x"),
        "x"
    );
    assert_eq!(
        md("<head><title>T</title><meta x><link y></head><body>b</body>"),
        "b"
    );
    // A head left open is closed by the first body element.
    assert_eq!(md("<head><title>T</title><p>b"), "b");
    assert_eq!(
        md("a<svg><text>s</text><path/></svg>b<math>m</math><template>t</template>c"),
        "abc"
    );
    assert_eq!(
        md(
            "<form>f<select><option>o</select><button>b</button><textarea><p>t</textarea><input value=i></form>"
        ),
        "f"
    );
    assert_eq!(
        md("<iframe><p>i</p></iframe><noembed>e</noembed><object>o</object>x"),
        "x"
    );
    assert_eq!(md("<noscript><p>kept</p></noscript>"), "kept");
    assert_eq!(
        md("a<plaintext><b>x</b> &amp;"),
        "a\n\n\\<b\\>x\\</b\\> \\&amp;"
    );
    assert_eq!(md("<!-- c --><!doctype html>x"), "x");
    // Raw text of a dropped element beyond the stack's capacity is still dropped.
    let deep = format!("{}<script>evil()</script>ok", "<div>".repeat(100));
    assert_eq!(md(&deep), "ok");
}

#[test]
fn implied_closing_without_reconstruction() {
    assert_eq!(md("<p>a<div>b</div>"), "a\n\nb");
    assert_eq!(md("<p>a<p>b"), "a\n\nb");
    assert_eq!(md("<h1>a<h2>b</h1>c"), "# a\n\n## b\n\nc");
    // Misnested: `</b>` closes `i` too; nothing is reopened.
    assert_eq!(md("<b>a<i>b</b>c</i>d"), "**a*b***cd");
    assert_eq!(md("x</p></div></b>y"), "xy");
    // Unclosed elements end at EOF.
    assert_eq!(md("<b><a href='/x'>y"), "**[y](https://news.example/x)**");
}

#[test]
fn end_tags_follow_the_spec_scopes() {
    // Another element's end tag closes nothing past a special element.
    assert_eq!(md("<span><div>x</span>y</div>z"), "xy\n\nz");
    // A block's end tag nothing past a table (cell).
    assert_eq!(md("<div><table><tr><td>a</div>b</table>c"), "ab\n\nc");
    // A formatting element's closes the block above it (nothing reopened).
    assert_eq!(md("<b>a<section>b</b>c</section>d"), "**a**\n\n**b**\n\ncd");
    // `</tr>` closes its cell.
    assert_eq!(md("<table><tr><td>a</tr><tr><td>b</table>"), "a\\\nb");
}

#[test]
fn deep_structure_beyond_the_stack_is_ignored() {
    let limits = Limits {
        max_depth: 4,
        ..Limits::default()
    };
    let html = "<div><div><div><div><b>x</b><h1>y</h1></div></div></div></div>z";
    let out = convert(html, Format::Html, None, &limits, &Filter::default()).markdown;
    assert_eq!(out, "xy\n\nz");
}

#[test]
fn dropped_elements_beyond_the_stack_stay_dropped() {
    let divs = "<div>".repeat(64);
    assert_eq!(
        md(&format!(
            "{divs}a<select><option>o<b>p</b></select>b<template><p>t</p></template>c\
             <button>u</button>d<script>s</script>e"
        )),
        "abcde"
    );
    // Only its own end tag closes it; nested ones counted.
    assert_eq!(md(&format!("{divs}<svg><svg></svg>x</div></svg>y")), "y");
}

#[test]
fn the_output_limit_closes_open_constructs() {
    let cut = |html: &str, n: usize| {
        let limits = Limits {
            output_bytes: n,
            ..Limits::default()
        };
        let out = convert(
            html,
            Format::Html,
            Some(&base()),
            &limits,
            &Filter::default(),
        );
        assert!(out.markdown.len() <= n, "{n}: {:?}", out.markdown);
        assert_safe(&out.markdown);
        (out.markdown, out.truncated)
    };
    assert_eq!(cut("<p>abc</p>", 3), ("abc".into(), false));
    assert_eq!(cut("<p>abcd</p>", 3), ("abc".into(), true));
    assert_eq!(cut("<b>abcdef</b>", 6), ("**ab**".into(), true));
    // A link cut short is dropped, the text before it kept.
    assert_eq!(cut("see <a href='/x'>the long link</a>", 30).0, "see");
    assert_eq!(
        cut("<p>a</p><pre>1\n2\n3\n4</pre>", 14).0,
        "a\n\n```\n1\n2\n```"
    );
    assert_eq!(cut("x <code>long code span</code>", 10).0, "x");
    assert_eq!(cut("&lt;&lt;&lt;", 5).0, "\\<\\<");
    for n in 0..60 {
        cut(
            "<blockquote><ul><li><b><a href='/x'>a <code>b</code> c</a></b><pre>p\nq</pre></ul></blockquote>",
            n,
        );
    }
}

#[test]
fn the_token_limit_cuts() {
    let limits = Limits {
        max_tokens: 4,
        ..Limits::default()
    };
    let out = convert(
        "<p>a</p><p>b</p><p>c</p>",
        Format::Html,
        None,
        &limits,
        &Filter::default(),
    );
    // `<p>`, `a`, `</p>`, `<p>`: `b` is the fifth.
    assert_eq!(out.markdown, "a");
    assert!(out.truncated);
}
