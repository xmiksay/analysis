//! Analysis reads ([`read`]: the view, the filtered list) and writes
//! ([`write`]: upsert, delete, the supersede bookkeeping).

mod read;
mod write;

pub use read::{list, view};
pub use write::{delete, upsert};

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, AnalysisModel};
use crate::domain::validate;
use crate::error::AppError;

/// The analysis of a path slug (a malformed one: 404).
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<AnalysisModel>, AppError> {
    Ok(repo::by_slug(db, space_id, validate::path_slug(slug)?).await?)
}
