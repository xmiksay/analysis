//! Who wrote a version or added a record: a user or an API token, with its
//! label at that time (kept when the user / token is gone).

use sea_orm::ConnectionTrait;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::AppError;
use crate::space::repo::{tokens, users};
use crate::space::scope::{ActorId, SpaceScope};

/// Who wrote a version: a user or an API token, with its label at the time.
#[derive(Debug, Serialize, ToSchema)]
pub struct Author {
    pub user_id: Option<Uuid>,
    pub token_id: Option<Uuid>,
    pub label: String,
}

impl Author {
    /// From the stored `author_*` / `created_by_*` columns.
    pub fn new(user_id: Option<Uuid>, token_id: Option<Uuid>, label: String) -> Self {
        Self {
            user_id,
            token_id,
            label,
        }
    }

    /// The instance admin's CLI (neither a user nor a token).
    pub fn cli() -> Self {
        Self::new(None, None, "CLI".into())
    }
}

/// `(user_id, token_id, label)` of the caller, as a write stores them.
pub(crate) async fn actor(
    db: &impl ConnectionTrait,
    scope: &SpaceScope,
) -> Result<(Option<Uuid>, Option<Uuid>, String), AppError> {
    Ok(match scope.actor {
        ActorId::User(id) => {
            let u = users::by_id(db, id).await?;
            let label = u.and_then(|u| u.name.or(u.email));
            (Some(id), None, label.unwrap_or_else(|| "user".into()))
        }
        ActorId::Token(id) => {
            let t = tokens::by_id(db, id).await?;
            let label = t.map_or_else(|| "API token".into(), |t| format!("API token {}", t.name));
            (None, Some(id), label)
        }
    })
}
