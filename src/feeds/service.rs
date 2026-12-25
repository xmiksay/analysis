//! What the feeds say, for a space a feed token opened: the Atom document of
//! its latest digests and the widget. No HTTP types: `feeds::mod` serves them.

use sea_orm::ConnectionTrait;

use super::{LATEST, atom, entry, widget};
use crate::domain::digests::{run_key, service as digests};
use crate::domain::series::service::snapshot as snapshots;
use crate::domain::series::snapshot::SeriesSnapshotQuery;
use crate::domain::series::snapshot_cache::SnapshotCache;
use crate::error::AppError;
use crate::render::Renderer;
use crate::shares::html::Lang;
use crate::sharing::public::html::t;
use crate::space::repo::SpaceModel;

/// The Atom document of `s` (served on `origin`), labels in `lang`.
pub async fn atom(
    db: &impl ConnectionTrait,
    renderer: &Renderer,
    s: &SpaceModel,
    origin: &str,
    lang: Lang,
) -> Result<String, AppError> {
    let latest = digests::latest(db, s.id, LATEST).await?;
    let mut entries = Vec::with_capacity(latest.len());
    for d in &latest {
        let url = format!("{origin}/digests/{}", run_key(d.run));
        entries.push(atom::Entry {
            id: url.clone(),
            title: d.title.clone(),
            updated: d.updated_at,
            published: d.run,
            alternate: url,
            summary: d.summary.clone(),
            html: entry::html(db, renderer, s.id, origin, lang, d).await?,
        });
    }
    let feed = atom::Feed {
        id: format!("{origin}/digests"),
        title: format!("{} — {}", s.name, t(lang, "digests")),
        // A merge write of an older run moves its `updated_at`, not its place.
        updated: latest
            .iter()
            .map(|d| d.updated_at)
            .max()
            .unwrap_or(s.created_at),
        author: s.name.clone(),
        alternate: format!("{origin}/digests"),
        self_href: format!("{origin}/feeds/{}/digests.atom", s.slug),
        entries,
    };
    Ok(atom::render(&feed))
}

/// The widget of `s` (served on `origin`): the pinned snapshot through `cache`.
pub async fn widget(
    db: &impl ConnectionTrait,
    cache: &SnapshotCache,
    s: &SpaceModel,
    origin: &str,
) -> Result<widget::Widget, AppError> {
    let pinned = SeriesSnapshotQuery {
        pinned: Some(true),
        ..SeriesSnapshotQuery::default()
    };
    let (snap, latest) = tokio::try_join!(
        snapshots::snapshot(db, cache, s.id, &pinned),
        digests::latest(db, s.id, 1),
    )?;
    let space = widget::WidgetSpace {
        slug: s.slug.clone(),
        name: s.name.clone(),
    };
    Ok(widget::widget(space, origin, latest.first(), &snap))
}
