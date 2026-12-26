//! The only way to read another space: a [`ReadScope`] (the caller's own space
//! and the publishers it follows, each follow still backed by a grant or a
//! public publisher) hands out [`Publisher`]s, and [`public`] the public
//! spaces for the web. A `Publisher` is built here only (`src/layering/`
//! checks it), so every cross-space read starts from one of the two.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, PeerRow};
use crate::error::AppError;
use crate::space;
use crate::space::visibility::Visibility;

/// A space whose shared results the caller may read.
#[derive(Clone, Debug)]
pub struct Publisher {
    id: Uuid,
    slug: String,
    name: String,
    description: String,
    visibility: Visibility,
    indexable: bool,
    share_news: bool,
}

impl Publisher {
    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn is_public(&self) -> bool {
        self.visibility == Visibility::Public
    }

    /// Its public pages may be indexed.
    pub fn indexable(&self) -> bool {
        self.is_public() && self.indexable
    }

    /// It shares its triaged news (read per request: off hides them at once).
    pub fn shares_news(&self) -> bool {
        self.share_news
    }
}

impl From<PeerRow> for Publisher {
    fn from(r: PeerRow) -> Self {
        Self {
            id: r.id,
            slug: r.slug,
            name: r.name,
            description: r.description,
            visibility: r.visibility,
            indexable: r.indexable,
            share_news: r.share_news,
        }
    }
}

/// What a space may read: itself and the publishers it follows.
#[derive(Clone, Debug)]
pub struct ReadScope {
    own: Uuid,
    own_slug: String,
    followed: Vec<Publisher>,
}

impl ReadScope {
    /// The scope of space `own`: its valid follows (a grant or a public
    /// publisher), read now.
    pub async fn load(db: &impl ConnectionTrait, own: Uuid) -> Result<Self, AppError> {
        let me = space::service::load(db, own).await?;
        let followed = repo::followed(db, own).await?;
        Ok(Self {
            own,
            own_slug: me.slug,
            followed: followed.into_iter().map(Publisher::from).collect(),
        })
    }

    pub fn own(&self) -> Uuid {
        self.own
    }

    pub fn own_slug(&self) -> &str {
        &self.own_slug
    }

    /// The publishers it follows, by slug.
    pub fn followed(&self) -> &[Publisher] {
        &self.followed
    }

    /// The followed publisher `slug`; any other (unknown, not followed, the
    /// own space) is a 404, so a space never reveals itself.
    pub fn publisher(&self, slug: &str) -> Result<&Publisher, AppError> {
        self.find(slug).ok_or(AppError::NotFound)
    }

    /// The followed publisher `slug`, if any.
    pub fn find(&self, slug: &str) -> Option<&Publisher> {
        self.followed.iter().find(|p| p.slug == slug)
    }
}

/// The public space `slug` (anyone may read it), else 404 (also a slug no
/// space can have, before the database).
pub async fn public(db: &impl ConnectionTrait, slug: &str) -> Result<Publisher, AppError> {
    space::slug::shape(slug, space::slug::MIN_LEN, space::slug::MAX_LEN)
        .map_err(|_| AppError::NotFound)?;
    let s = space::service::by_slug(db, slug)
        .await?
        .filter(|s| s.visibility == Visibility::Public)
        .ok_or(AppError::NotFound)?;
    Ok(Publisher {
        id: s.id,
        slug: s.slug,
        name: s.name,
        description: s.description,
        visibility: s.visibility,
        indexable: s.indexable,
        share_news: s.share_news,
    })
}
