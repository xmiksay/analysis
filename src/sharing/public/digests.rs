//! A public space's digests (phase 14): `/p/{space}/digests` (the latest
//! 50), `/p/{space}/digests/{run}` (the text, its shared links, the frozen
//! markets table) and its drawings `…/blocks/{n}`. The pages' HTML is pure
//! ([`list_html`], [`digest_html`]).

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::html::{self, Site, date, link, shell, t};
use super::{draw, html_response, lang, or_gone, page_text, site, with_blocks};
use crate::app::AppState;
use crate::domain::digests::{DigestsQuery, run_key};
use crate::domain::series::snapshot::{SeriesSnapshot, format_change, round_value};
use crate::error::AppError;
use crate::shares::html::{Lang, escape};
use crate::sharing::read::{self, Style};
use crate::sharing::scope;
use crate::sharing::views::{SharedDigest, SharedDigestItem};

/// Digests on the list page.
const LATEST: u64 = 50;

/// A label of these pages in the page's language.
fn label(lang: Lang, key: &str) -> &'static str {
    let cs = lang == Lang::Cs;
    match key {
        "digest" if cs => "Souhrn běhu",
        "digest" => "Run digest",
        "pages" if cs => "Přehledy",
        "pages" => "Overview pages",
        "analyses" if cs => "Analýzy",
        "analyses" => "Analyses",
        "markets" if cs => "Trhy",
        "markets" => "Markets",
        "as_of" if cs => "stav k",
        "as_of" => "as of",
        "series" if cs => "Řada",
        "series" => "Series",
        "last" if cs => "Poslední",
        _ => "Last",
    }
}

/// `YYYY-MM-DD HH:MM` (UTC).
fn when(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%Y-%m-%d %H:%M UTC").to_string()
}

/// `/p/{slug}/digests`: the latest digests, newest first.
pub fn list_html(site: &Site, items: &[SharedDigestItem]) -> String {
    let mut main = format!("<header><h1>{}</h1></header>", t(site.lang, "digests"));
    if items.is_empty() {
        main.push_str(&format!("<p class=\"meta\">{}</p>", t(site.lang, "none")));
    } else {
        main.push_str("<ul>");
        for d in items {
            let href = site.path(&format!("/digests/{}", run_key(d.run)));
            main.push_str(&format!(
                "<li>{} <span class=\"meta\">{}</span>{}</li>",
                link(&href, &d.title),
                when(d.run),
                if d.summary.is_empty() {
                    String::new()
                } else {
                    format!(
                        "<br>{}",
                        escape(&crate::shares::html::description(&d.summary))
                    )
                }
            ));
        }
        main.push_str("</ul>");
    }
    shell(site, "/digests", t(site.lang, "digests"), "", &main)
}

/// The frozen markets table: series, last value with its unit and date, the
/// 1d / 1m / 1y changes.
fn markets(site: &Site, m: &SeriesSnapshot) -> String {
    if m.rows.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "<h2>{}</h2><p class=\"meta\">{} {}</p><table><thead><tr><th>{}</th><th>{}</th>\
         <th>1d</th><th>1m</th><th>1y</th></tr></thead><tbody>",
        label(site.lang, "markets"),
        label(site.lang, "as_of"),
        when(m.as_of),
        label(site.lang, "series"),
        label(site.lang, "last"),
    );
    for r in &m.rows {
        let last = match &r.last {
            Some(p) => format!(
                "{} {} <span class=\"meta\">{}</span>",
                round_value(p.value),
                escape(&r.unit),
                date(p.ts)
            ),
            None => "—".into(),
        };
        out.push_str(&format!(
            "<tr><td>{}</td><td>{last}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&r.name),
            format_change(r.change_1d, r.change_unit),
            format_change(r.change_1m, r.change_unit),
            format_change(r.change_1y, r.change_unit),
        ));
    }
    out.push_str("</tbody></table>");
    out
}

/// A digest: its text (`body_html`), its links to shared records, the frozen
/// markets table.
pub fn digest_html(site: &Site, d: &SharedDigest, body_html: &str) -> String {
    let mut main = format!(
        "<header><p class=\"meta\">{kind} · {when}</p><h1>{title}</h1></header>\
         <article>{body_html}</article>",
        kind = link(&site.path("/digests"), label(site.lang, "digest")),
        when = when(d.run),
        title = escape(&d.title),
    );
    let pages: Vec<String> = d
        .pages
        .iter()
        .filter_map(|p| {
            let slug = p.page.as_ref()?;
            let href = site.path(&format!("/topics/{}/overview/{slug}", p.topic));
            Some(link(&href, p.title.as_deref().unwrap_or(slug)))
        })
        .collect();
    let analyses: Vec<String> = d
        .analyses
        .iter()
        .map(|a| {
            let href = site.path(&format!("/analyses/{}", a.slug));
            link(&href, a.title.as_deref().unwrap_or(&a.slug))
        })
        .collect();
    for (key, items) in [("pages", pages), ("analyses", analyses)] {
        if !items.is_empty() {
            main.push_str(&format!(
                "<h2>{}</h2><ul><li>{}</li></ul>",
                label(site.lang, key),
                items.join("</li><li>")
            ));
        }
    }
    main.push_str(&markets(site, &d.markets));
    let path = format!("/digests/{}", run_key(d.run));
    let text = format!("{}\n\n{}", d.summary, d.body);
    shell(site, &path, &d.title, &text, &main)
}

pub async fn list(
    State(state): State<AppState>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let q = DigestsQuery {
            limit: Some(LATEST),
            ..DigestsQuery::default()
        };
        let items = read::digests(&state.db, &p, &Style::Web, &q).await?;
        let base = state.hosts.base_url();
        let body = list_html(&site(&base, &p, lang), &items.items);
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

pub async fn digest(
    State(state): State<AppState>,
    Path((space, run)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = lang(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let d = read::digest(&state.db, &p, &Style::Web, &run).await?;
        let base = state.hosts.base_url();
        let s = site(&base, &p, lang);
        let at = s.path(&format!("/digests/{}", run_key(d.run)));
        let md = with_blocks(&page_text(&d.summary, &d.body), &at);
        let body = digest_html(&s, &d, &html::markdown(&s, &md));
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

pub async fn block(
    State(state): State<AppState>,
    Path((space, run, n)): Path<(String, String, String)>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let d = read::digest(&state.db, &p, &Style::Web, &run).await?;
    draw(&state, &p, &page_text(&d.summary, &d.body), &n).await
}

#[cfg(test)]
#[path = "digests_tests.rs"]
mod tests;
