use super::*;
use crate::domain::kinds::SourceRelevance;
use crate::domain::sources::SiteRules;
use crate::domain::validate::SUMMARY_MAX;
use crate::ingest::convert::Selector;

fn base() -> Url {
    Url::parse("https://feeds.example/rss").expect("url")
}

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000, 0).expect("time")
}

const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel>
    <title>Example  News</title>
    <item><title>First &amp; best</title><link>https://www.news.example/a?utm_source=x</link>
      <guid>id-1</guid><pubDate>Tue, 15 Dec 2026 10:00:00 GMT</pubDate>
      <description>&lt;p&gt;Hello &lt;b&gt;world&lt;/b&gt;&lt;script&gt;x()&lt;/script&gt;&lt;/p&gt;</description></item>
    <item><title>Relative</title><link>/b</link></item>
    <item><title>No link</title><description>x</description></item>
    <item><title>Bad scheme</title><link>javascript:alert(1)</link></item>
    </channel></rss>"#;

#[test]
fn maps_rss_items() {
    let p = parse(
        RSS.as_bytes(),
        &base(),
        now(),
        FeedArticles::Auto,
        &Sites::default(),
    )
    .expect("feed");
    assert_eq!(p.title, "Example News");
    assert_eq!(p.skipped, 2);
    assert_eq!(p.items.len(), 2);
    let a = &p.items[0];
    assert_eq!(a.url, "https://www.news.example/a?utm_source=x");
    assert_eq!(a.canonical_url, "https://news.example/a");
    assert_eq!(a.domain, "news.example");
    assert_eq!(a.guid.as_deref(), Some("id-1"));
    assert_eq!(a.title, "First & best");
    assert!(a.summary.contains("Hello **world**"), "{}", a.summary);
    assert!(!a.summary.contains("x()"));
    assert_eq!(a.published_at.to_rfc3339(), "2026-12-15T10:00:00+00:00");
    let b = &p.items[1];
    assert_eq!(b.url, "https://feeds.example/b");
    assert_eq!(b.guid, None);
    assert_eq!(b.published_at, now());
}

#[test]
fn maps_atom_and_rss1() {
    let atom = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
        <title type="html">&lt;b&gt;Atom&lt;/b&gt; feed</title><id>urn:f</id><updated>2026-12-01T00:00:00Z</updated>
        <entry><id>urn:e1</id><title>E1</title><updated>2026-12-02T00:00:00Z</updated>
          <link rel="enclosure" href="https://cdn.example/x.mp3"/>
          <link rel="alternate" href="https://atom.example/e1"/>
          <content type="html">&lt;p&gt;Body&lt;/p&gt;</content></entry></feed>"#;
    let p = parse(
        atom.as_bytes(),
        &base(),
        now(),
        FeedArticles::Auto,
        &Sites::default(),
    )
    .expect("atom");
    // Titles are plain text, never markdown.
    assert_eq!(p.title, "Atom feed");
    let e = &p.items[0];
    assert_eq!(e.url, "https://atom.example/e1");
    assert_eq!(e.guid.as_deref(), Some("urn:e1"));
    assert_eq!(e.summary, "Body");
    assert_eq!(e.published_at.to_rfc3339(), "2026-12-02T00:00:00+00:00");

    let rdf = r#"<?xml version="1.0"?><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/">
        <channel rdf:about="https://rdf.example/"><title>RDF</title><link>https://rdf.example/</link></channel>
        <item rdf:about="https://rdf.example/1"><title>One</title><link>https://rdf.example/1</link></item>
        </rdf:RDF>"#;
    let p = parse(
        rdf.as_bytes(),
        &base(),
        now(),
        FeedArticles::Auto,
        &Sites::default(),
    )
    .expect("rss 1.0");
    assert_eq!(p.title, "RDF");
    assert_eq!(p.items[0].url, "https://rdf.example/1");
    assert_eq!(p.items[0].title, "One");
}

#[test]
fn no_external_entities() {
    let xxe = r#"<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>
        <rss version="2.0"><channel><title>&xxe;</title>
        <item><title>T &xxe;</title><link>https://x.example/1</link></item></channel></rss>"#;
    // The entity is not resolved: it stays literal text.
    let p = parse(
        xxe.as_bytes(),
        &base(),
        now(),
        FeedArticles::Auto,
        &Sites::default(),
    )
    .expect("parsed");
    assert_eq!(p.title, "&xxe;");
    assert_eq!(p.items.len(), 1);
    assert_eq!(p.items[0].title, "T &xxe;");
    assert_eq!(
        parse(
            b"<html>nope</html>",
            &base(),
            now(),
            FeedArticles::Auto,
            &Sites::default()
        )
        .err(),
        Some(INVALID_FEED)
    );
}

#[test]
fn plain_text_summaries_are_escaped_and_dates_clamped() {
    let atom = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
        <title>T</title><id>urn:f</id><updated>2026-12-01T00:00:00Z</updated>
        <entry><id>urn:e1</id><title>E1</title><published>2099-01-01T00:00:00Z</published>
          <link href="https://atom.example/e1"/>
          <summary type="text">&lt;img src=x onerror="alert(1)"&gt; [c](javascript:alert(2))</summary>
        </entry></feed>"#;
    let p = parse(
        atom.as_bytes(),
        &base(),
        now(),
        FeedArticles::Auto,
        &Sites::default(),
    )
    .expect("atom");
    let s = &p.items[0].summary;
    assert_eq!(s.matches('<').count(), s.matches(r"\<").count(), "{s}");
    assert!(s.contains(r"\[c\](javascript"), "{s}");
    assert_eq!(p.items[0].published_at, now());
}

#[test]
fn deep_summaries_neither_crash_nor_stall() {
    for n in [10_000, 100_000] {
        let deep = format!("{}deep", "&lt;div&gt;".repeat(n));
        let rss = format!(
            r#"<rss version="2.0"><channel><title>x</title><item><title>t</title>
            <link>https://x.example/1</link><description>{deep}</description></item></channel></rss>"#
        );
        let start = std::time::Instant::now();
        let p = parse(
            rss.as_bytes(),
            &base(),
            now(),
            FeedArticles::Auto,
            &Sites::default(),
        )
        .expect("feed");
        // 64 KiB of input processed: the text past it is not reached.
        assert!(p.items[0].summary.chars().count() <= SUMMARY_MAX);
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }
}

#[test]
fn caps_entries_and_texts() {
    let long_title = "t".repeat(800);
    let mut xml = String::from(r#"<rss version="2.0"><channel><title>x</title>"#);
    for i in 0..(MAX_ENTRIES + 20) {
        xml +=
            &format!("<item><title>{long_title}</title><link>https://x.example/{i}</link></item>");
    }
    xml += "</channel></rss>";
    let p = parse(
        xml.as_bytes(),
        &base(),
        now(),
        FeedArticles::Auto,
        &Sites::default(),
    )
    .expect("feed");
    assert_eq!(p.items.len(), MAX_ENTRIES);
    assert_eq!(p.items[0].title.chars().count(), TITLE_MAX);
    assert!(p.items[0].title.ends_with('…'));
}

#[test]
fn long_guids_are_hashed() {
    assert_eq!(guid("  "), None);
    assert_eq!(guid(" a "), Some("a".into()));
    let long = "x".repeat(GUID_MAX_BYTES + 1);
    let h = guid(&long).expect("hash");
    assert!(h.starts_with("sha256:") && h.len() == 71, "{h}");
    assert_eq!(guid(&long), Some(h));
    assert_eq!(
        guid(&"x".repeat(GUID_MAX_BYTES)).map(|g| g.len()),
        Some(1024)
    );
}

fn content_feed(content: &str, summary: Option<&str>) -> String {
    let summary = summary
        .map(|s| format!("<description>{s}</description>"))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0"?><rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/">
        <channel><title>C</title><item><title>I</title><link>https://c.example/1</link>{summary}
        <content:encoded><![CDATA[{content}]]></content:encoded></item></channel></rss>"#
    )
}

fn first(xml: &str, articles: FeedArticles) -> FeedItem {
    let mut p = parse(xml.as_bytes(), &base(), now(), articles, &Sites::default()).expect("feed");
    p.items.remove(0)
}

#[test]
fn full_content_becomes_the_article_by_the_setting() {
    let long = format!(
        "<p>{}</p><script>evil()</script><a href='/rel'>rel</a>",
        "Long body text. ".repeat(100)
    );
    let teaser = "<p>Only a teaser.</p>";
    let xml = content_feed(&long, Some("Short description"));

    let auto = first(&xml, FeedArticles::Auto);
    let FeedArticle::Content(md) = &auto.article else {
        panic!("{:?}", auto.article)
    };
    assert!(
        md.contains("Long body text") && md.contains("https://c.example/rel"),
        "{md}"
    );
    assert!(!md.contains("evil"), "{md}");
    assert_eq!(auto.summary, "Short description");
    assert_eq!(first(&xml, FeedArticles::Fetch).article, FeedArticle::Fetch);

    // Markup does not count: a short text in lots of tags is a teaser.
    let padded = format!("<div class='{}'>Only a teaser.</div>", "x".repeat(3000));
    for t in [teaser, padded.as_str()] {
        let xml = content_feed(t, None);
        assert_eq!(first(&xml, FeedArticles::Auto).article, FeedArticle::Fetch);
        let feed = first(&xml, FeedArticles::Feed);
        assert!(matches!(feed.article, FeedArticle::Content(_)));
        // No description: the summary comes from the content.
        assert_eq!(feed.summary, "Only a teaser.");
    }

    let rss_without = r#"<rss version="2.0"><channel><title>x</title><item><title>t</title>
        <link>https://x.example/1</link><description>d</description></item></channel></rss>"#;
    assert_eq!(
        first(rss_without, FeedArticles::Feed).article,
        FeedArticle::None
    );
    assert_eq!(
        first(rss_without, FeedArticles::Auto).article,
        FeedArticle::Fetch
    );
}

fn sites(domain: &str, include: &[&str], exclude: &[&str], fetch_articles: bool) -> Sites {
    let parse = |s: &[&str]| {
        s.iter()
            .map(|s| Selector::parse(s).expect("selector"))
            .collect()
    };
    let rules = SiteRules {
        filter: Filter {
            include: parse(include),
            exclude: parse(exclude),
        },
        fetch_articles,
        ..SiteRules::default()
    };
    Sites::new([(domain.to_string(), rules)])
}

fn with_sites(xml: &str, articles: FeedArticles, sites: &Sites) -> FeedItem {
    let mut p = parse(xml.as_bytes(), &base(), now(), articles, sites).expect("feed");
    p.items.remove(0)
}

#[test]
fn source_settings_filter_content_and_disable_fetching() {
    let html = "<nav>Menu</nav><div class=story><p>Story</p><aside>Ad</aside></div>";
    let xml = content_feed(html, Some("S"));
    // Feed content gets the exclude selectors only: a fragment rarely holds
    // the page's include container, so no "full page stored" note either.
    let s = sites("c.example", &[".story"], &["aside", "nav"], true);
    let e = with_sites(&xml, FeedArticles::Feed, &s);
    assert_eq!(e.article, FeedArticle::Content("Story".into()));
    assert_eq!(e.article_note, None);
    let s = sites("c.example", &["main"], &["aside"], true);
    let e = with_sites(&xml, FeedArticles::Feed, &s);
    assert_eq!(e.article, FeedArticle::Content("Menu\n\nStory".into()));
    assert_eq!(e.article_note, None);
    // Another domain's record does not apply, nor a parent domain's.
    for other in ["b.example", "example"] {
        let e = with_sites(
            &xml,
            FeedArticles::Feed,
            &sites(other, &[], &["nav", "aside"], true),
        );
        assert_eq!(
            e.article,
            FeedArticle::Content("Menu\n\nStory\n\nAd".into()),
            "{other}"
        );
    }
    // Fetching disabled: no article unless the content is taken.
    let off = sites("c.example", &[], &[], false);
    assert_eq!(
        with_sites(&xml, FeedArticles::Fetch, &off).article,
        FeedArticle::None
    );
    assert_eq!(
        with_sites(&xml, FeedArticles::Auto, &off).article,
        FeedArticle::None
    );
    assert!(matches!(
        with_sites(&xml, FeedArticles::Feed, &off).article,
        FeedArticle::Content(_)
    ));
    // An `ignore` source is not fetched either.
    let ignored = Sites::new([(
        "c.example".to_string(),
        SiteRules {
            relevance: SourceRelevance::Ignore,
            ..SiteRules::default()
        },
    )]);
    assert_eq!(
        with_sites(&xml, FeedArticles::Fetch, &ignored).article,
        FeedArticle::None
    );
}

#[test]
fn atom_content_text_and_html() {
    let body = "Atom body &lt;b&gt;x&lt;/b&gt; ".repeat(200);
    for (kind, expect) in [("html", "**x**"), ("text", r"\<b\>x\</b\>")] {
        let atom = format!(
            r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
            <title>T</title><id>urn:f</id><updated>2026-12-01T00:00:00Z</updated>
            <entry><id>urn:e1</id><title>E1</title><updated>2026-12-01T00:00:00Z</updated>
              <link href="https://atom.example/e1"/><summary>S</summary>
              <content type="{kind}">{body}</content></entry></feed>"#
        );
        let e = first(&atom, FeedArticles::Auto);
        let FeedArticle::Content(md) = &e.article else {
            panic!("{kind}: {:?}", e.article)
        };
        assert!(md.contains(expect), "{kind}: {md}");
        assert_eq!(e.summary, "S");
    }
}

#[test]
fn titles_are_plain_text_and_text_summaries_keep_paragraphs() {
    let atom = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
        <title>T</title><id>urn:f</id><updated>2026-12-01T00:00:00Z</updated>
        <entry><id>urn:e1</id><updated>2026-12-01T00:00:00Z</updated>
          <title type="html">&lt;p&gt;A &lt;b&gt;*bold*&lt;/b&gt;&lt;/p&gt;&lt;p&gt;[x](y) &amp;amp; z&lt;script&gt;s()&lt;/script&gt;&lt;/p&gt;</title>
          <link href="https://atom.example/e1"/>
          <summary type="text">First line
second line

Second &lt;para&gt;</summary></entry></feed>"#;
    let e = &parse(
        atom.as_bytes(),
        &base(),
        now(),
        FeedArticles::Fetch,
        &Sites::default(),
    )
    .expect("atom")
    .items[0];
    // Entities decoded, tags and scripts gone, nothing markdown-escaped.
    assert_eq!(e.title, "A *bold* [x](y) & z");
    let (first, second) = e.summary.split_once("\n\n").expect("paragraphs");
    assert!(
        first.starts_with("First line") && first.ends_with("second line"),
        "{first}"
    );
    assert!(
        !first.contains("line second"),
        "a line break, not a space: {first}"
    );
    assert_eq!(second, r"Second \<para\>");
}
