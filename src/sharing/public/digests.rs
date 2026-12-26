//! A public space's digests (phase 14): `/p/{space}/digests` (the latest
//! 50), `/p/{space}/digests/{run}` (the text, its shared links, the frozen
//! markets table) and its drawings `…/blocks/{n}`. The pages' HTML is pure
//! ([`list_html`], [`digest_html`]).

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::blocks::{BlockQuery, draw};
use super::html::{self, Site, date, link, shell};
use super::{html_response, or_gone, page_text, site, with_blocks};
use crate::app::AppState;
use crate::domain::digests::{DigestsQuery, run_key};
use crate::domain::series::snapshot::{ChangeUnit, format_change, round_value};
use crate::error::AppError;
use crate::extract::Params;
use crate::public_html::{Label, Lang, description, escape};
use crate::sharing::read::{self, Style};
use crate::sharing::scope;
use crate::sharing::views::{SharedDigest, SharedDigestItem};

/// Digests on the list page.
const LATEST: u64 = 50;

/// `YYYY-MM-DD HH:MM` (UTC).
fn when(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d %H:%M UTC").to_string()
}

/// `/p/{slug}/digests`: the latest digests, newest first.
pub fn list_html(site: &Site, items: &[SharedDigestItem]) -> String {
    let mut main = format!("<header><h1>{}</h1></header>", site.label(Label::Digests));
    if items.is_empty() {
        main.push_str(&format!(
            "<p class=\"meta\">{}</p>",
            site.label(Label::Nothing)
        ));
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
                    format!("<br>{}", escape(&description(&d.summary)))
                }
            ));
        }
        main.push_str("</ul>");
    }
    shell(site, "/digests", site.label(Label::Digests), "", &main)
}

/// A stored markets table as these pages read it: only the fields shown,
/// each optional, so a table frozen in an older or newer shape still reads
/// (one that does not is left out).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Frozen {
    as_of: Option<DateTime<Utc>>,
    rows: Vec<FrozenRow>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct FrozenRow {
    name: String,
    unit: String,
    change_unit: Option<ChangeUnit>,
    last: Option<FrozenPoint>,
    change_1d: Option<f64>,
    change_1m: Option<f64>,
    change_1y: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct FrozenPoint {
    ts: DateTime<Utc>,
    value: f64,
}

/// The frozen markets table: series, last value with its unit and date, the
/// 1d / 1m / 1y changes (also of each Atom entry, `crate::feeds`).
pub(crate) fn markets(lang: Lang, stored: &serde_json::Value) -> String {
    let m: Frozen = serde_json::from_value(stored.clone()).unwrap_or_default();
    if m.rows.is_empty() {
        return String::new();
    }
    let as_of = m.as_of.map(when).unwrap_or_default();
    let mut out = format!(
        "<h2>{}</h2><p class=\"meta\">{} {as_of}</p><table><thead><tr><th>{}</th><th>{}</th>\
         <th>1d</th><th>1m</th><th>1y</th></tr></thead><tbody>",
        lang.label(Label::Markets),
        lang.label(Label::AsOf),
        lang.label(Label::Series),
        lang.label(Label::Last),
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
        let unit = r.change_unit.unwrap_or(ChangeUnit::Pct);
        out.push_str(&format!(
            "<tr><td>{}</td><td>{last}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&r.name),
            format_change(r.change_1d, unit),
            format_change(r.change_1m, unit),
            format_change(r.change_1y, unit),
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
        kind = link(&site.path("/digests"), site.label(Label::Digest)),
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
    for (label, items) in [(Label::OverviewPages, pages), (Label::Analyses, analyses)] {
        if !items.is_empty() {
            main.push_str(&format!(
                "<h2>{}</h2><ul><li>{}</li></ul>",
                site.label(label),
                items.join("</li><li>")
            ));
        }
    }
    main.push_str(&markets(site.lang, &d.markets));
    let path = format!("/digests/{}", run_key(d.run));
    let text = format!("{}\n\n{}", d.summary, d.body);
    shell(site, &path, &d.title, &text, &main)
}

pub async fn list(
    State(state): State<AppState>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = Lang::from_headers(&headers);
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
    let lang = Lang::from_headers(&headers);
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
    Params(q): Params<BlockQuery>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let d = read::digest(&state.db, &p, &Style::Web, &run).await?;
    draw(&state, &p, &page_text(&d.summary, &d.body), &n, q).await
}

#[cfg(test)]
#[path = "digests_tests.rs"]
mod tests;
