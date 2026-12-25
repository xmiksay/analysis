//! `/api/space/connector-keys…`: the space's API keys of the keyed series
//! connector providers. Editors see which providers have a key; admins (people,
//! not API tokens) also its last 4 characters, when and by whom it was set, and
//! set, replace or delete it. The key is never returned. Not over MCP. Rules:
//! `service::connector_keys`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::app::AppState;
use crate::connectors::Provider;
use crate::domain::authors::Author;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::space::repo::connector_keys::KeyModel;
use crate::space::role::Role;
use crate::space::scope::{Editor, UserAdmin};
use crate::space::service::connector_keys as service;

/// One keyed provider's key, without the key.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConnectorKeyState {
    /// `fred`, `arad`, `tiingo` or `twelvedata`.
    pub provider: String,
    pub set: bool,
    /// The key's last 4 characters (admins; `null` for a key stored before they
    /// were kept or one shorter than 16 characters).
    pub last4: Option<String>,
    /// When it was set (admins).
    pub set_at: Option<DateTime<Utc>>,
    /// Who set it, with the label at the time; `CLI` for the operator's CLI
    /// (admins; `null` for a key stored before it was kept).
    pub set_by: Option<Author>,
}

impl ConnectorKeyState {
    fn of(provider: Provider, row: Option<KeyModel>, details: bool) -> Self {
        let set = row.is_some();
        let row = row.filter(|_| details);
        Self {
            provider: provider.as_str().into(),
            set,
            last4: row.as_ref().and_then(|r| r.last4.clone()),
            set_at: row.as_ref().map(|r| r.updated_at),
            set_by: row.and_then(|r| {
                r.set_by_label
                    .map(|l| Author::new(r.set_by_user_id, r.set_by_token_id, l))
            }),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetConnectorKey {
    /// 8–500 printable ASCII characters without spaces (trimmed).
    pub key: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConnectorKeySaved {
    pub key: ConnectorKeyState,
    /// The provider's series that had failed for their key (`key_missing`,
    /// `key_unreadable`), now due: they sync within a minute.
    pub series_due: u64,
}

/// The keyed provider of the path; another name is 404.
fn provider_of(name: &str) -> Result<Provider, AppError> {
    service::keyed(name).ok_or(AppError::NotFound)
}

#[utoipa::path(
    operation_id = "list_connector_keys",
    get, path = "/api/space/connector-keys", tag = "settings",
    responses(
        (status = 200, description = "Every keyed provider, whether the space has its key (editor+); \
            `last4`, `set_at` and `set_by` for admins (people) only, else `null`. Never the key",
            body = Vec<ConnectorKeyState>),
        (status = 403, description = "`forbidden`", body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Editor,
) -> Result<Json<Vec<ConnectorKeyState>>, AppError> {
    let details = scope.role >= Role::Admin && scope.user_id().is_some();
    let states = service::states(&state.db, scope.space_id).await?;
    Ok(Json(
        states
            .into_iter()
            .map(|(p, row)| ConnectorKeyState::of(p, row, details))
            .collect(),
    ))
}

#[utoipa::path(
    operation_id = "set_connector_key",
    put, path = "/api/space/connector-keys/{provider}", tag = "settings",
    params(("provider" = String, Path, description = "`fred`, `arad`, `tiingo`, `twelvedata`")),
    request_body = SetConnectorKey,
    responses(
        (status = 200, description = "Stored encrypted, replacing the previous key (admin, not API \
            tokens); the provider's series that failed for their key are due at once",
            body = ConnectorKeySaved),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 404, description = "`not_found`: not a keyed provider", body = ErrorBody),
        (status = 422, description = "`validation` (`key`: `required`, `too_short`, `too_long`, \
            `invalid`)", body = ErrorBody),
    )
)]
pub async fn set(
    State(state): State<AppState>,
    scope: UserAdmin,
    Path(provider): Path<String>,
    Body(body): Body<SetConnectorKey>,
) -> Result<Json<ConnectorKeySaved>, AppError> {
    let provider = provider_of(&provider)?;
    let (row, series_due) =
        service::set_by(&state.db, &state.key, &scope.scope, provider, &body.key).await?;
    tracing::info!(
        space = %scope.space_id,
        user = %scope.user_id,
        provider = provider.as_str(),
        series_due,
        "connector key set"
    );
    Ok(Json(ConnectorKeySaved {
        key: ConnectorKeyState::of(provider, Some(row), true),
        series_due,
    }))
}

#[utoipa::path(
    operation_id = "delete_connector_key",
    delete, path = "/api/space/connector-keys/{provider}", tag = "settings",
    params(("provider" = String, Path, description = "`fred`, `arad`, `tiingo`, `twelvedata`")),
    responses(
        (status = 204, description = "Deleted (admin, not API tokens): the provider's series fail \
            with `key_missing`"),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 404, description = "`not_found`: not a keyed provider, or no key stored",
            body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: UserAdmin,
    Path(provider): Path<String>,
) -> Result<StatusCode, AppError> {
    let provider = provider_of(&provider)?;
    if !service::unset(&state.db, scope.space_id, provider).await? {
        return Err(AppError::NotFound);
    }
    tracing::info!(
        space = %scope.space_id,
        user = %scope.user_id,
        provider = provider.as_str(),
        "connector key deleted"
    );
    Ok(StatusCode::NO_CONTENT)
}
