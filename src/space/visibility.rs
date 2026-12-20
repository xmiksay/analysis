//! Who may read a space's results (phase 11, `docs/api/spaces.md`).

use sea_orm::{DeriveActiveEnum, EnumIter};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// `private`: only members and the spaces it granted read (and that follow
/// it); `public`: also anyone on the web (`/p/{space}/`) and any space that
/// follows it without a grant.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    ToSchema,
    EnumIter,
    DeriveActiveEnum,
)]
#[serde(rename_all = "snake_case")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
pub enum Visibility {
    #[default]
    Private,
    Public,
}
