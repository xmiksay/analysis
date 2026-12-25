//! A digest as one feed entry's HTML: the summary and body (raw HTML as text,
//! the app's links made absolute, images as their alt text — a feed reader
//! has no session to load them), each ```` ```chart ```` / ```` ```mermaid ````
//! block as inline SVG drawn by the renderer (its cache applies; every SVG
//! sanitized), the structured links and the frozen markets table.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::domain::digests::repo::DigestModel;
use crate::domain::digests::service::stored_pages;
use crate::error::AppError;
use crate::render::{ChartLayout, Renderer, fences};
use crate::shares::html::{Lang, body_with_links, escape};
use crate::shares::snapshot::public_link;
use crate::sharing::public::digests::markets;
use crate::sharing::public::html::t;
use crate::sharing::public::page_text;
use crate::sharing::read::media;

/// A link's destination in a feed: `http(s)` / `mailto:` as written, an app
/// path (`/analyses/…`, `/@{space}/…`) absolute on the space `origin`,
/// anything else dropped (`None`: its label only).
pub fn href(origin: &str, dest: &str) -> Option<String> {
    let d = dest.trim();
    if public_link(d) {
        Some(d.to_string())
    } else if d.starts_with('/') {
        // Behind the origin, even `//host` stays a path of the space host.
        Some(format!("{origin}{d}"))
    } else {
        None
    }
}

/// The text's markdown as HTML with each block replaced by `drawn[i]`.
pub fn text_html(md: &str, origin: &str, drawn: &[String], nonce: &str) -> String {
    let found = media::blocks(md);
    let marker = |i: usize| format!("FEEDBLOCK{nonce}N{i}X");
    let md = fences::replace(md, &found, |i, _| marker(i));
    let mut html = body_with_links(&md, |d| href(origin, d), |_| None);
    for (i, svg) in drawn.iter().enumerate() {
        let m = marker(i);
        let alone = format!("<p>{m}</p>");
        html = if html.contains(&alone) {
            html.replacen(&alone, &format!("<figure>{svg}</figure>"), 1)
        } else {
            html.replacen(&m, svg, 1)
        };
    }
    html
}

/// The structured links: overview pages / reviews, analyses, series.
fn links_html(origin: &str, lang: Lang, d: &DigestModel) -> Result<String, AppError> {
    let a = |path: &str, label: &str| {
        format!(
            "<li><a href=\"{}\">{}</a></li>",
            escape(&format!("{origin}{path}")),
            escape(label)
        )
    };
    let pages: String = stored_pages(d)?
        .iter()
        .map(|p| {
            let at = match &p.page {
                Some(page) => format!("/topics/{}/overview/{page}", p.topic),
                None => format!("/topics/{}/review", p.topic),
            };
            a(&at, at.trim_start_matches("/topics/"))
        })
        .collect();
    let analyses: String = (d.analyses.iter())
        .map(|s| a(&format!("/analyses/{s}"), s))
        .collect();
    let series: String = (d.series.iter())
        .map(|s| a(&format!("/series/{s}"), s))
        .collect();
    let mut out = String::new();
    for (key, items) in [
        ("pages_reviews", pages),
        ("topic_analyses", analyses),
        ("series_list", series),
    ] {
        if !items.is_empty() {
            out.push_str(&format!("<h2>{}</h2><ul>{items}</ul>", t(lang, key)));
        }
    }
    Ok(out)
}

/// The entry HTML of `d` (a digest of `space_id`, served on `origin`).
pub async fn html(
    db: &impl ConnectionTrait,
    renderer: &Renderer,
    space_id: Uuid,
    origin: &str,
    lang: Lang,
    d: &DigestModel,
) -> Result<String, AppError> {
    let md = page_text(&d.summary, &d.body);
    let mut drawn = Vec::new();
    for f in media::blocks(&md) {
        drawn.push(
            renderer
                // Feed readers get the wide drawing: no media query reaches them.
                .render(db, space_id, f.kind, &f.body, ChartLayout::Wide)
                .await
                .svg
                .to_string(),
        );
    }
    // A marker no text can foresee, so none is mistaken for a block.
    let nonce = Uuid::new_v4().simple().to_string();
    let mut out = text_html(&md, origin, &drawn, &nonce);
    out.push_str(&links_html(origin, lang, d)?);
    out.push_str(&markets(lang, &d.markets));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: &str = "https://acme.analysis.test";

    #[test]
    fn app_paths_become_absolute_others_stay_or_go() {
        assert_eq!(href(O, " /analyses/a "), Some(format!("{O}/analyses/a")));
        assert_eq!(href(O, "//evil.test/x"), Some(format!("{O}//evil.test/x")));
        assert_eq!(href(O, "https://x.cz/a"), Some("https://x.cz/a".into()));
        assert_eq!(href(O, "javascript:alert(1)"), None);
        assert_eq!(href(O, "relative/path"), None);
    }

    #[test]
    fn blocks_become_the_drawn_svg_and_raw_html_stays_text() {
        let md = "Intro [a](/analyses/a) <script>x</script> ![img](/api/media/0123456789abcdef.png)\n\n\
                  ```chart\nseries: a\n```\n\n- item\n  ```mermaid\n  pie\n  ```\n\n\
                  FEEDBLOCKnN0X stays";
        let drawn = vec!["<svg>A</svg>".to_string(), "<svg>B</svg>".to_string()];
        let html = text_html(md, O, &drawn, "n0nce");
        assert!(
            html.contains(&format!("<a href=\"{O}/analyses/a\">a</a>")),
            "{html}"
        );
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("img"), "the alt text: {html}");
        assert!(html.contains("<figure><svg>A</svg></figure>"), "{html}");
        assert!(html.contains("<svg>B</svg>"), "{html}");
        assert!(html.contains("FEEDBLOCKnN0X stays"), "{html}");
        assert!(!html.contains("FEEDBLOCKn0nce"), "{html}");
    }
}
