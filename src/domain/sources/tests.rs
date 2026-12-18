use std::collections::BTreeMap;

use super::*;

fn input(include: &[&str], exclude: &[&str]) -> SourceSettings {
    SourceSettings {
        include: include.iter().map(|s| s.to_string()).collect(),
        exclude: exclude.iter().map(|s| s.to_string()).collect(),
        ..SourceSettings::default()
    }
}

fn errors(i: &SourceSettings) -> BTreeMap<String, String> {
    match validate(i) {
        Err(AppError::Validation(e)) => e,
        other => panic!("{other:?}"),
    }
}

#[test]
fn selectors_are_trimmed_and_checked_one_by_one() {
    let v = validate(&input(&[" article ", "div.body > p"], &["nav"])).expect("valid");
    assert_eq!(v.include, ["article", "div.body > p"]);
    assert_eq!(v.exclude, ["nav"]);
    let long = "a".repeat(SELECTOR_MAX + 1);
    let e = errors(&input(&["p", "p, div", "", &long], &["a:hover"]));
    let want = [
        ("exclude[0]", "invalid_selector"),
        ("include[1]", "invalid_selector"),
        ("include[2]", "invalid_selector"),
        ("include[3]", "too_long"),
    ];
    assert_eq!(e, want.map(|(k, v)| (k.to_string(), v.to_string())).into());
    let many: Vec<&str> = vec!["p"; SELECTORS_MAX + 1];
    assert_eq!(errors(&input(&many, &[]))["include"], "too_many");
    assert!(validate(&input(&vec!["p"; SELECTORS_MAX], &[])).is_ok());
}

#[test]
fn headers_are_printable_and_bounded() {
    let mut i = input(&[], &[]);
    i.user_agent = Some("  Mozilla/5.0 (X11) Reader/1.0 ".into());
    i.accept_language = Some(" ".into());
    let v = validate(&i).expect("valid");
    assert_eq!(
        v.user_agent.as_deref(),
        Some("Mozilla/5.0 (X11) Reader/1.0")
    );
    assert_eq!(v.accept_language, None);
    i.user_agent = Some("bad\r\nX-Injected: 1".into());
    i.accept_language = Some("x".repeat(ACCEPT_LANGUAGE_MAX + 1));
    let e = errors(&i);
    assert_eq!(e["user_agent"], "invalid");
    assert_eq!(e["accept_language"], "too_long");
    i.user_agent = Some("ž".into());
    assert_eq!(errors(&i)["user_agent"], "invalid");
    i.user_agent = Some("u".repeat(USER_AGENT_MAX + 1));
    assert_eq!(errors(&i)["user_agent"], "too_long");
}

#[test]
fn accept_language_shapes() {
    for ok in [
        "cs",
        "*",
        "en-US",
        "cs, en;q=0.8",
        "de-CH,de;q=0.9,en;q=0.8,*;q=0.5",
        "zh-Hant-TW ; q=1.000",
        "en;q=0",
        "sl-rozaj-biske",
    ] {
        assert!(accept_language_ok(ok), "{ok}");
    }
    for bad in [
        "",
        "cs,",
        "c s",
        "en;q=2",
        "en;q=0.1234",
        "en;q=1.5",
        "en;x=1",
        "en;q=0.5;q=0.4",
        "toolonglang",
        "1en",
        "en_US",
        "en-",
    ] {
        assert!(!accept_language_ok(bad), "{bad}");
    }
}

#[test]
fn only_the_exact_domain_applies() {
    let sites = Sites::new([
        ("example.com".to_string(), SiteRules::default()),
        ("com".to_string(), SiteRules::default()),
    ]);
    assert!(sites.for_domain("example.com").is_some());
    assert!(sites.for_domain("news.example.com").is_none());
    assert!(sites.for_domain("other.com").is_none());
    assert!(Sites::default().for_domain("example.com").is_none());
}

#[test]
fn ignored_or_disabled_sources_are_not_fetched() {
    assert!(SiteRules::default().fetches());
    let off = SiteRules {
        fetch_articles: false,
        ..SiteRules::default()
    };
    assert!(!off.fetches());
    for (relevance, fetches) in [
        (SourceRelevance::Ignore, false),
        (SourceRelevance::Low, true),
        (SourceRelevance::Primary, true),
    ] {
        let r = SiteRules {
            relevance,
            ..SiteRules::default()
        };
        assert_eq!(r.fetches(), fetches, "{relevance:?}");
    }
}

#[test]
fn an_unconfigured_domain_has_the_defaults() {
    let v = SourceView::unconfigured("example.com".into());
    let d = SiteRules::default();
    assert!(!v.configured && v.created_at.is_none());
    assert_eq!(
        (v.relevance, v.fetch_articles, v.try_md_variant),
        (d.relevance, d.fetch_articles, d.try_md_variant)
    );
    assert!(v.include.is_empty() && v.exclude.is_empty() && v.user_agent.is_none());
    let i: SourceInput = serde_json::from_str("{}").expect("empty input");
    let new = i.merge(None);
    assert_eq!((new.relevance, new.fetch_articles), (d.relevance, true));
    assert_eq!(
        (v.images, new.images),
        (SourceImages::Proxy, SourceImages::Proxy)
    );
}

#[test]
fn a_write_merges_over_the_stored_record() {
    let stored = SourceSettings {
        relevance: SourceRelevance::High,
        include: vec!["article".into()],
        user_agent: Some("UA".into()),
        fetch_articles: false,
        try_md_variant: true,
        images: SourceImages::Link,
        ..SourceSettings::default()
    };
    let parse = |j: &str| serde_json::from_str::<SourceInput>(j).expect(j);
    let kept = parse(r#"{"exclude": ["nav"]}"#).merge(Some(stored.clone()));
    assert_eq!(kept.exclude, ["nav"]);
    assert_eq!(
        SourceSettings {
            exclude: Vec::new(),
            ..kept
        },
        stored
    );
    let json = r#"{"relevance": null, "include": [], "user_agent": null,
                   "fetch_articles": null, "try_md_variant": null, "images": null}"#;
    assert_eq!(parse(json).merge(Some(stored)), SourceSettings::default());
}

#[test]
fn stored_rows_become_rules() {
    let now = chrono::Utc::now();
    let row = repo::SourceModel {
        space_id: uuid::Uuid::new_v4(),
        domain: "example.com".into(),
        relevance: SourceRelevance::High,
        include: vec!["article".into(), "p,".into()],
        exclude: vec![".ad".into()],
        try_md_variant: true,
        user_agent: Some("UA".into()),
        accept_language: None,
        fetch_articles: false,
        images: SourceImages::Link,
        created_at: now,
        updated_at: now,
    };
    let r = SiteRules::from(row);
    // A stored selector the parser refuses now is skipped.
    assert_eq!(r.filter.include.len(), 1);
    assert_eq!(r.filter.exclude.len(), 1);
    assert!(r.try_md_variant && !r.fetches());
    assert_eq!(r.relevance, SourceRelevance::High);
    assert_eq!(r.user_agent.as_deref(), Some("UA"));
    assert_eq!(r.images, SourceImages::Link);
}
