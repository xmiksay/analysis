use chrono::TimeZone;

use super::*;
use crate::domain::kinds::{AnalysisRelevance, Confidence, Impact};
use crate::sharing::SpaceRef;

fn site(indexable: bool) -> Site<'static> {
    Site {
        base: "https://analysis.test",
        slug: "pub",
        name: "Pub <space>",
        indexable,
        lang: Lang::En,
    }
}

fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0)
        .single()
        .expect("date")
}

fn shared(status: AnalysisStatus) -> SharedAnalysis {
    SharedAnalysis {
        space: SpaceRef {
            slug: "pub".into(),
            name: "Pub".into(),
        },
        slug: "a".into(),
        title: "A <b>".into(),
        summary: "Sum".into(),
        body: "Body".into(),
        status,
        supersedes: None,
        superseded_by: vec!["b".into()],
        relevance: AnalysisRelevance::Normal,
        impact: Impact::Neutral,
        confidence: Confidence::Medium,
        keywords: Vec::new(),
        topics: vec!["t".into()],
        sources: Vec::new(),
        news: Vec::new(),
        cross_links: Vec::new(),
        created_at: at(),
        updated_at: at(),
    }
}

#[test]
fn not_indexable_pages_are_noindex_without_canonical() {
    let html = analysis(&site(false), &shared(AnalysisStatus::Active), "<p>x</p>");
    assert!(html.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"));
    assert!(!html.contains("canonical"));
    assert!(html.contains("<title>A &lt;b&gt;</title>"), "{html}");
    assert!(html.contains("<a href=\"/p/pub/\">Pub &lt;space&gt;</a>"));
    assert!(!html.contains("class=\"banner\""));
}

#[test]
fn indexable_pages_have_canonical_urls() {
    let html = analysis(&site(true), &shared(AnalysisStatus::Superseded), "");
    assert!(html.contains("content=\"index, follow\""));
    assert!(
        html.contains("<link rel=\"canonical\" href=\"https://analysis.test/p/pub/analyses/a\">")
    );
    assert!(html.contains("class=\"banner\""), "{html}");
    assert!(html.contains("<a href=\"/p/pub/analyses/b\">b</a>"));
}

#[test]
fn markdown_keeps_public_links_and_own_images_only() {
    let md = "[x](https://x.cz) [p](/p/other/topics/t) [a](/analyses/a) [s](/@pub/topics/t)\n\n\
              ![c](/p/pub/analyses/a/blocks/0) ![o](/p/other/media/k.png) <b>raw</b>";
    let html = markdown(&site(false), md);
    assert!(html.contains("<a href=\"https://x.cz\" rel=\"nofollow noopener noreferrer\">x</a>"));
    assert!(
        html.contains("<a href=\"/p/other/topics/t\">p</a>"),
        "{html}"
    );
    assert!(!html.contains("href=\"/analyses/a\""));
    assert!(!html.contains("href=\"/@pub"));
    assert!(html.contains("<img src=\"/p/pub/analyses/a/blocks/0\" alt=\"c\""));
    assert!(!html.contains("/p/other/media"));
    assert!(html.contains("&lt;b&gt;raw&lt;/b&gt;"), "{html}");
}

#[test]
fn the_index_nests_the_tree() {
    let topic = |slug: &str, parent: Option<&str>| SharedTopic {
        slug: slug.into(),
        parent: parent.map(Into::into),
        title: slug.to_uppercase(),
        position: 0,
    };
    let html = index(
        &site(false),
        "About",
        &[topic("a", None), topic("b", Some("a"))],
        &[],
        false,
    );
    assert!(
        html.contains("<ul><li><a href=\"/p/pub/topics/a\">A</a><ul><li><a href=\"/p/pub/topics/b\">B</a></li></ul></li></ul>"),
        "{html}"
    );
    assert!(html.contains("Nothing yet."));
    assert!(
        html.contains("<a href=\"/p/pub/digests\">Run digests</a>"),
        "{html}"
    );
    assert!(!html.contains("/p/pub/news"), "not shared: {html}");
    let shared = index(&site(false), "", &[], &[], true);
    assert!(
        shared.contains(" · <a href=\"/p/pub/news\">News</a>"),
        "{shared}"
    );
}

#[test]
fn the_sitemap_lists_absolute_urls() {
    let xml = sitemap(&site(true), &[("/analyses/a".into(), at())]);
    assert!(xml.contains("<loc>https://analysis.test/p/pub/</loc>"));
    assert!(xml.contains(
        "<url><loc>https://analysis.test/p/pub/analyses/a</loc><lastmod>2026-12-01T08:00:00Z</lastmod></url>"
    ));
}

#[test]
fn the_policy_forbids_framing_and_scripts() {
    assert!(CSP.contains("frame-ancestors 'none'"));
    assert!(CSP.contains("default-src 'none'"));
    assert!(!CSP.contains("script-src"));
}

#[test]
fn nothing_widens_the_page_on_a_phone() {
    // Drawings scale to the width, a long URL wraps, a wide table (the markets) scrolls in its own box.
    for rule in [
        "img,svg{max-width:100%;height:auto}",
        "main{overflow-wrap:break-word}",
        "table{border-collapse:collapse;display:block;overflow-x:auto}",
    ] {
        assert!(CSS.contains(rule), "{rule}");
    }
}
