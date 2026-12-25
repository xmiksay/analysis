use super::*;
use crate::domain::kinds::FeedArticles;
use crate::domain::sources::Sites;
use crate::ingest::parse::{Parsed, parse};

fn rss(items: usize, item: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><rss version="2.0"><channel><title>x</title>{}</channel></rss>"#,
        item.repeat(items)
    )
}

#[test]
fn normal_feeds_pass() {
    let item = r#"<item><title>t</title><link>https://a.example/</link><category domain="d">c</category></item>"#;
    assert_eq!(check(rss(MAX_ENTRIES + 20, item).as_bytes()), Ok(()));
    assert_eq!(check(rss(ENTRIES_MAX, "<item/>").as_bytes()), Ok(()));
    let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><b>t</b></div></title></entry></feed>"#;
    assert_eq!(check(atom.as_bytes()), Ok(()));
    let json = r#"{"version":"https://jsonfeed.org/version/1.1","title":"{[,,,]}","items":[{"id":"1","url":"https://a.example/","content_text":"a, b, \"c, {d}\""}]}"#;
    assert_eq!(check(json.as_bytes()), Ok(()));
    // No feed at all: feed-rs refuses it.
    assert_eq!(check(b"plain text"), Ok(()));
}

#[test]
fn markup_without_elements_is_not_counted() {
    let html = "<p>x</p>".repeat(NODES_MAX);
    for wrapped in [
        format!("<!--{html}-->"),
        format!("<![CDATA[{html}]]>"),
        format!("<?pi {html}?>"),
        format!("&lt;item&gt;{}", "&lt;item/&gt;".repeat(ENTRIES_MAX)),
    ] {
        let doc = rss(
            1,
            &format!("<item><description>{wrapped}</description></item>"),
        );
        assert_eq!(check(doc.as_bytes()), Ok(()), "{}", &wrapped[..20]);
    }
    // A `>` or a `<item` inside a quoted value ends or opens nothing.
    let quoted = rss(
        1,
        &format!(r#"<item a="{}">x</item>"#, "<item/>".repeat(NODES_MAX)),
    );
    assert_eq!(check(quoted.as_bytes()), Ok(()));
}

#[test]
fn entry_and_node_bombs_are_refused() {
    let entries = rss(ENTRIES_MAX + 1, "<item/>");
    assert_eq!(check(entries.as_bytes()), Err(TOO_MANY_NODES));
    let atom = format!(
        r#"<feed xmlns="http://www.w3.org/2005/Atom">{}</feed>"#,
        "<atom:entry></atom:entry>".repeat(ENTRIES_MAX + 1)
    );
    assert_eq!(check(atom.as_bytes()), Err(TOO_MANY_NODES));
    // One entry, many links / categories.
    let links = rss(1, &format!("<item>{}</item>", "<link/>".repeat(NODES_MAX)));
    assert_eq!(check(links.as_bytes()), Err(TOO_MANY_NODES));
    let attrs = rss(1, &format!("<item{}/>", r#" a="""#.repeat(NODES_MAX)));
    assert_eq!(check(attrs.as_bytes()), Err(TOO_MANY_NODES));
    // A DOCTYPE skips to its first `>` only.
    let doctype = format!("<!DOCTYPE rss [ <!ENTITY a 'b'> ]>{entries}");
    assert_eq!(check(doctype.as_bytes()), Err(TOO_MANY_NODES));
    let json = format!(r#"{{"items":[{}{{}}]}}"#, "{},".repeat(NODES_MAX));
    assert_eq!(check(json.as_bytes()), Err(TOO_MANY_NODES));
    let tags = format!(
        r#"{{"items":[{{"tags":[{}""]}}]}}"#,
        r#""","#.repeat(NODES_MAX)
    );
    assert_eq!(check(tags.as_bytes()), Err(TOO_MANY_NODES));
}

#[test]
fn encodings_that_are_not_ascii_compatible_are_refused() {
    // U+2722 is the bytes 22 27 in UTF-16LE: a fake `"` then `'` that would
    // hide the entries after it from a byte scan.
    let doc = format!(
        "\u{feff}<rss><channel><item a=\"\u{2722}\"/>{}<item b='x'/></channel></rss>",
        "<item/>".repeat(ENTRIES_MAX + 1)
    );
    let utf16: Vec<u8> = doc.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(check(&utf16), Err(UNSUPPORTED_ENCODING));
    let small: Vec<u8> = rss(1, "<item/>")
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    assert_eq!(check(&small), Err(UNSUPPORTED_ENCODING));
    let iso2022 = b"<?xml version=\"1.0\" encoding=\"ISO-2022-JP\"?><rss>\x1b$B\"'\x1b(B</rss>";
    assert_eq!(check(iso2022), Err(UNSUPPORTED_ENCODING));
    let declared = b"\xef\xbb\xbf<?xml version='1.0' encoding='utf-16'?><rss/>";
    assert_eq!(check(declared), Err(UNSUPPORTED_ENCODING));
    // An ASCII-compatible legacy encoding is scanned as is, so are raw
    // controls (feed-rs reads them; the stored text drops them).
    let latin2 =
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-2\"?><rss><item a=\"\xb9\xe8\"/></rss>";
    assert_eq!(check(latin2), Ok(()));
    assert_eq!(check(b"<rss><title>a\0\x1bb</title></rss>"), Ok(()));
    assert_eq!(
        check(b"<?xml version=\"1.0\" encoding=\"nonsense\"?><rss/>"),
        Ok(())
    );
}

fn parse_str(body: &str) -> Result<Parsed, &'static str> {
    let base = url::Url::parse("https://feeds.example/").expect("url");
    let now = chrono::DateTime::from_timestamp(1_800_000_000, 0).expect("time");
    parse(
        body.as_bytes(),
        &base,
        now,
        FeedArticles::Auto,
        &Sites::default(),
    )
}

#[test]
fn parse_refuses_a_bomb_and_still_reads_every_format() {
    let start = std::time::Instant::now();
    // ~5 MiB, as the fetch cap allows: refused without building an entry.
    let bomb = format!("{{\"items\":[{}{{}}]}}", "{},".repeat(1_700_000));
    assert_eq!(parse_str(&bomb).map(|_| ()), Err(TOO_MANY_NODES));
    let bomb = rss(750_000, "<item/>");
    assert_eq!(parse_str(&bomb).map(|_| ()), Err(TOO_MANY_NODES));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());

    let item = "<item><title>R</title><link>https://a.example/r</link></item>";
    assert_eq!(parse_str(&rss(2, item)).expect("rss").items.len(), 2);
    let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>A</title>
        <entry><id>urn:a</id><title>A1</title><link href="https://a.example/a"/></entry></feed>"#;
    let a = parse_str(atom).expect("atom");
    assert_eq!((a.items.len(), a.items[0].title.as_str()), (1, "A1"));
    let json = r#"{"version":"https://jsonfeed.org/version/1.1","title":"J",
        "items":[{"id":"j1","url":"https://a.example/j","title":"J1","content_text":"a, {b}"}]}"#;
    let j = parse_str(json).expect("json feed");
    assert_eq!(j.title, "J");
    assert_eq!(j.items[0].url, "https://a.example/j");
    assert_eq!(j.items[0].guid.as_deref(), Some("j1"));
}
