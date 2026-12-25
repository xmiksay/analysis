use chrono::TimeZone as _;

use super::*;

const SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn page(title: &str, md: &str) -> String {
    let p = Page {
        token: "tok",
        kind: ShareKind::Analysis,
        title,
        markdown: md,
        source_url: Some("https://x.cz/a?b=1&c=\"2\""),
        snapshot_at: Utc
            .with_ymd_and_hms(2026, 12, 19, 10, 0, 0)
            .single()
            .expect("date"),
        pdf: true,
    };
    render(&p, Lang::En)
}

#[test]
fn raw_html_is_escaped() {
    let out = body(
        "<script>alert(1)</script>\n\nHi <b onclick=x>there</b>",
        "t",
    );
    assert!(!out.contains("<script"), "{out}");
    assert!(!out.contains("<b "), "{out}");
    assert!(out.contains("&lt;script&gt;"), "{out}");
}

#[test]
fn only_safe_links_are_links() {
    let out = body(
        "[a](javascript:alert(1)) [b](https://x.cz/?q=\"1\") [c](/analyses/a) [d](data:text/html,x)",
        "t",
    );
    assert_eq!(out.matches("<a ").count(), 1, "{out}");
    assert!(
        out.contains(
            "<a href=\"https://x.cz/?q=%221%22\" rel=\"nofollow noopener noreferrer\">b</a>"
        ) || out.contains("<a href=\"https://x.cz/?q=&quot;1&quot;\""),
        "{out}"
    );
    assert!(!out.contains("javascript"), "{out}");
}

#[test]
fn only_frozen_images_are_shown() {
    let md =
        format!("![chart \"x\"](img/{SHA}.png) ![ext](https://x.cz/a.png) ![m](/api/media/a.png)");
    let out = body(&md, "tok");
    assert!(
        out.contains(&format!(
            "<img src=\"/s/tok/img/{SHA}\" alt=\"chart &quot;x&quot;\" loading=\"lazy\">"
        )),
        "{out}"
    );
    assert_eq!(out.matches("<img").count(), 1, "{out}");
    assert!(out.contains("ext") && out.contains(" m"), "{out}");
}

#[test]
fn the_page_escapes_its_metadata() {
    let out = page("<i>T</i> & \"q\"", "Text **bold**.");
    assert!(
        out.contains("<title>&lt;i&gt;T&lt;/i&gt; &amp; &quot;q&quot;</title>"),
        "{out}"
    );
    assert!(out.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"));
    assert!(
        out.contains("<meta property=\"og:description\" content=\"Text bold.\">"),
        "{out}"
    );
    assert!(
        out.contains("href=\"https://x.cz/a?b=1&amp;c=&quot;2&quot;\""),
        "{out}"
    );
    assert!(out.contains("<a href=\"/s/tok/pdf\">Download PDF</a>"));
    assert!(out.contains("Analysis · snapshot of 2026-12-19"));
}

#[test]
fn the_style_matches_the_csp_hash() {
    let out = page("T", "x");
    let hash = STANDARD.encode(Sha256::digest(CSS.as_bytes()));
    assert!(CSP.contains(&hash));
    assert!(out.contains(&format!("<style>{CSS}</style>")));
    assert!(CSP.contains("frame-ancestors 'none'") && CSP.contains("default-src 'none'"));
}

#[test]
fn nothing_widens_the_page_on_a_phone() {
    // Drawings scale to the width, a long URL wraps, a wide table scrolls in its own box.
    for rule in [
        "img,svg{max-width:100%;height:auto}",
        "main{overflow-wrap:break-word}",
        "table{border-collapse:collapse;display:block;overflow-x:auto}",
    ] {
        assert!(CSS.contains(rule), "{rule}");
    }
}

#[test]
fn description_is_the_start_of_the_text() {
    let long = "word ".repeat(100);
    let d = description(&format!("# Head\n\n{long}"));
    assert!(d.starts_with("Head word word"), "{d}");
    assert!(
        d.ends_with('…') && d.chars().count() <= DESCRIPTION_MAX + 1,
        "{d}"
    );
    assert_eq!(description("*a*  \n`b`"), "a b");
}

#[test]
fn language_by_accept_language() {
    for (h, want) in [
        (None, Lang::En),
        (Some("cs-CZ,cs;q=0.9,en;q=0.8"), Lang::Cs),
        (Some("de, en;q=0.5, cs;q=0.7"), Lang::Cs),
        (Some("en-US,en;q=0.9,cs;q=0.8"), Lang::En),
        (Some("de"), Lang::En),
        (Some("cs;q=0"), Lang::En),
    ] {
        assert_eq!(Lang::from_accept(h), want, "{h:?}");
    }
    let p = Page {
        token: "t",
        kind: ShareKind::News,
        title: "T",
        markdown: "",
        source_url: None,
        snapshot_at: Utc::now(),
        pdf: true,
    };
    let cs = render(&p, Lang::Cs);
    assert!(cs.contains("lang=\"cs\"") && cs.contains("Stáhnout PDF") && cs.contains("Zpráva"));
    // No PDF service: no link to a download that would answer 503.
    let none = render(&Page { pdf: false, ..p }, Lang::En);
    assert!(
        !none.contains("/pdf") && !none.contains("Download PDF"),
        "{none}"
    );
}
