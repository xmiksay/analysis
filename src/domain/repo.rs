//! The per-space content write locks, shared by the domain repositories.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::repo_util::xact_lock;

/// What a content lock serializes, per space.
///
/// Lock order, to stay deadlock-free: `Topics` → `News` → `Analyses` →
/// `Pages`. A write that only *references* rows of a kind takes that kind's
/// lock shared ([`lock_shared`]) — e.g. every writer linking topics takes
/// `Topics` shared first, so a topic delete (exclusive) cannot remove a topic it
/// has just read. Tag upserts take `Tags` alone: content writers never wait for it;
/// feed upserts take `Feeds` alone (the per-space feed cap), source upserts
/// `Sources` alone (their cap). Multi-row news updates outside the `News` lock
/// (the domain-wide refetch, an analysis marking its news `analyzed`) lock
/// their rows in id order instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Tags,
    Feeds,
    Sources,
    Topics,
    News,
    Analyses,
    Pages,
}

impl Lock {
    fn key(self) -> &'static str {
        match self {
            Self::Tags => "tags",
            Self::Feeds => "feeds",
            Self::Sources => "sources",
            Self::Topics => "topics",
            Self::News => "news",
            Self::Analyses => "analyses",
            Self::Pages => "pages",
        }
    }
}

/// Serializes content writes of one kind in one space until the transaction
/// ends (`pg_advisory_xact_lock('analysis:{kind}:{space}')`): tree moves,
/// supersede chains and upserts by natural key stay consistent under
/// concurrent writers.
pub async fn lock(db: &impl ConnectionTrait, space_id: Uuid, what: Lock) -> anyhow::Result<()> {
    xact_lock(db, space_id, what.key(), false).await
}

/// The shared form of [`lock`]: concurrent with other shared holders, excludes
/// the exclusive one.
pub async fn lock_shared(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    what: Lock,
) -> anyhow::Result<()> {
    xact_lock(db, space_id, what.key(), true).await
}
