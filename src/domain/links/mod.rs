//! Links between records: internal links in markdown (relative UI paths,
//! [`extract`]) stored per source record in `links` by target **key**, not by
//! foreign key — a link to a missing record is kept (a warning on write) and
//! resolves once the record exists. Reads add the backlinks of a record and
//! map the external URLs of its texts to stored news (by canonical URL).

pub mod extract;
pub mod repo;
pub mod rewrite;
pub mod service;

use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::{LinkFrom, LinkTo};

/// Backlinks listed per record (by kind, title, key; `backlinks_total` counts
/// them all).
pub const BACKLINKS_MAX: u64 = 100;
/// Distinct internal links (and external URLs, and malformed record paths)
/// read from one text: later ones are ignored.
pub const LINKS_MAX: usize = 1000;
/// Distinct external URLs of one record looked up as news.
pub const LINKED_URLS_MAX: usize = 200;

/// A link target: its kind and normalized key (an analysis / topic / series
/// slug, a news or attachment id, `{topic}/{page}`, a review's topic slug, a
/// digest's run as `YYYY-MM-DDTHH:MM:SSZ`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub kind: LinkTo,
    pub key: String,
}

impl Target {
    pub fn new(kind: LinkTo, key: impl Into<String>) -> Self {
        Self {
            kind,
            key: key.into(),
        }
    }

    /// The UI path that links it.
    pub fn path(&self) -> String {
        match self.kind {
            LinkTo::Analysis => format!("/analyses/{}", self.key),
            LinkTo::News => format!("/news/{}", self.key),
            LinkTo::Attachment => format!("/attachments/{}", self.key),
            LinkTo::Topic => format!("/topics/{}", self.key),
            LinkTo::Series => format!("/series/{}", self.key),
            LinkTo::Digest => format!("/digests/{}", self.key),
            LinkTo::Review => format!("/topics/{}/review", self.key),
            LinkTo::OverviewPage => match self.key.split_once('/') {
                Some((t, p)) => format!("/topics/{t}/overview/{p}"),
                None => format!("/topics/{}/overview", self.key),
            },
        }
    }
}

/// A shared record of another space (`/@{space}/…`): an analysis, a topic
/// or an overview page.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CrossTarget {
    /// The space slug (lowercase).
    pub space: String,
    pub target: Target,
}

impl CrossTarget {
    /// The path that links it: `/@{space}` + the record's path.
    pub fn path(&self) -> String {
        format!("/@{}{}", self.space, self.target.path())
    }
}

/// A cross-space link of a text, resolved with the reader's permission.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct CrossLink {
    /// The path as written, normalized (`/@{space}/analyses/{slug}`, …).
    pub path: String,
    pub space: String,
    pub kind: LinkTo,
    /// Analysis / topic slug, `{topic}/{page}`.
    pub key: String,
    /// The reader may open it: its own space or one it follows, and the record
    /// exists there (and is shared). Otherwise the UI shows "unavailable".
    pub available: bool,
}

/// The record a body belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub kind: LinkFrom,
    pub id: Uuid,
}

/// A record whose current text links to the one shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Backlink {
    pub kind: LinkFrom,
    /// Analysis slug, news / attachment id, `{topic}/{page}` of an overview
    /// page, the topic slug of a review, a digest's run.
    pub key: String,
    /// The record's title (a review: its topic's title).
    pub title: String,
}

/// An external URL of the record's texts that is a stored news item (by
/// canonical URL).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct LinkedNews {
    /// The URL as written in the text.
    pub url: String,
    pub id: Uuid,
    pub title: String,
}

/// The link fields of a record's detail view.
#[derive(Clone, Debug, Default, Serialize, ToSchema)]
pub struct LinkInfo {
    /// The records whose current text links here: by kind, title, key; at
    /// most 100.
    pub backlinks: Vec<Backlink>,
    /// Every such record.
    pub backlinks_total: u64,
    /// External URLs of the texts that are stored news (not this item), in
    /// text order.
    pub linked_news: Vec<LinkedNews>,
    /// The texts' links to records of other spaces (`/@{space}/…`), in text
    /// order, each with whether the reader may open it.
    pub cross_links: Vec<CrossLink>,
}

#[cfg(test)]
mod tests {
    use super::extract::{Href, classify};
    use super::*;

    #[test]
    fn paths_round_trip() {
        for (kind, key) in [
            (LinkTo::Analysis, "a"),
            (LinkTo::News, "6f9619ff-8b86-d011-b42d-00c04fc964ff"),
            (LinkTo::Topic, "t"),
            (LinkTo::Review, "t"),
            (LinkTo::OverviewPage, "t/p"),
            (LinkTo::Attachment, "6f9619ff-8b86-d011-b42d-00c04fc964ff"),
            (LinkTo::Digest, "2026-12-25T06:00:00Z"),
        ] {
            let t = Target::new(kind, key);
            assert_eq!(classify(&t.path()), Href::Internal(t.clone()), "{t:?}");
        }
    }
}
