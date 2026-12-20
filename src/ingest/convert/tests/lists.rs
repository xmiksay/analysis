//! Content after a nested list is not a lazy continuation of its last item
//! (#12): checked on the output parsed by an independent markdown parser.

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

/// The list items open around the text `after` in `md` (0: top level).
fn items_around_after(md: &str) -> usize {
    let mut items = 0usize;
    for event in Parser::new(md) {
        match event {
            Event::Start(Tag::Item) => items += 1,
            Event::End(TagEnd::Item) => items -= 1,
            Event::Text(t) if t.contains("after") => {
                assert_eq!(t.trim_end(), "after", "joined text in {md:?}");
                return items;
            }
            _ => {}
        }
    }
    panic!("no `after` in {md:?}");
}

#[test]
fn a_block_after_a_nested_list_is_top_level() {
    for html in [
        "<ul><li>a<ul><li>b</li></ul></li></ul><p>after</p>",
        "<ul><li>a<ul><li>b</li></ul></li></ul>after",
        "<ol><li>a<ol><li>b</li></ol></li></ol>after",
        "<ul><li>a<ul><li>b<ul><li>c</li></ul></li></ul></li></ul>after",
        "<ul><li>a<ul><li>b</li></ul></li></ul><h2>after</h2>",
        "<ul><li>a<ul><li>b</li></ul></li></ul><pre>after</pre>",
    ] {
        assert_eq!(items_around_after(&md(html)), 0, "{html:?}");
    }
    for input in [
        "- a\n  - b\n\nafter",
        "1. a\n   1. b\n\nafter",
        "- a\n  - b\n    - c\n\nafter",
        "- a\n  - b\n\n# after",
        "- a\n  - b\n\n```\nafter\n```",
    ] {
        assert_eq!(items_around_after(&from_md(input)), 0, "{input:?}");
    }
}

#[test]
fn text_after_a_nested_list_stays_in_its_item() {
    assert_eq!(
        md("<ul><li>a<ul><li>b</li></ul>after</li></ul>"),
        "- a\n  - b\n\n  after"
    );
    for (html, items) in [
        ("<ul><li>a<ul><li>b</ul>after</ul>", 1),
        ("<ol><li>a<ol><li>b</ol>after<li>c</ol>", 1),
        ("<ul><li>a<ul><li>b<ul><li>c</ul>after</ul></ul>", 2),
        ("<ul><li>a<ul><li>b<ul><li>c</ul></ul>after</ul>", 1),
        (
            "<blockquote><ul><li>a<ul><li>b</ul>after</ul></blockquote>",
            1,
        ),
    ] {
        let out = md(html);
        assert_eq!(items_around_after(&out), items, "{html:?} → {out:?}");
    }
    assert_eq!(
        md("<blockquote><ul><li>a<ul><li>b</ul>after</ul></blockquote>"),
        "> - a\n>   - b\n>\n>   after"
    );
    assert_eq!(
        items_around_after(&from_md("- a\n  - b\n\n  after")),
        1,
        "markdown"
    );
}

#[test]
fn an_item_after_a_nested_list_keeps_the_list_tight() {
    assert_eq!(
        md("<ul><li>a<ul><li>b</ul></li><li>c</ul>"),
        "- a\n  - b\n- c"
    );
    assert_eq!(
        md("<ul><li>a<ul><li>b<ul><li>c</ul></ul><li>d</ul>"),
        "- a\n  - b\n    - c\n- d"
    );
    // A list right after the nested one in the same item: no blank needed.
    assert_eq!(
        md("<ul><li>a<ul><li>b</ul><ol><li>c</ol></ul>"),
        "- a\n  - b\n  1. c"
    );
}
