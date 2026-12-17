//! A space's own settings: its OIDC provider, SMTP and access policy. Owners
//! only, people only (not API tokens). Secrets are write-only: responses say
//! only whether one is set.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use sea_orm::{ActiveModelTrait, EntityTrait, Set, TransactionTrait, Unchanged};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::clients::redirect_uri;
use crate::auth::oidc::{self, Oidc, OidcConfig};
use crate::auth::session;
use crate::config::Secret;
use crate::crypto::Field;
use crate::entity::{space, user};
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::mail;
use crate::space::access::{self, AccessMode};
use crate::space::role::Role;
use crate::space::scope::UserOwner;

const CLIENT_ID_MAX: usize = 200;
const SECRET_MAX: usize = 2000;

#[derive(Debug, Serialize, ToSchema)]
pub struct OidcSettings {
    pub issuer: String,
    pub client_id: String,
    /// The secret itself is never returned.
    pub client_secret_set: bool,
    /// `{space origin}/api/auth/callback`: register it at the provider.
    pub redirect_uri: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SmtpSettings {
    /// An SMTP URL is stored (it carries credentials and is never returned).
    pub smtp_set: bool,
    pub from: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AccessPolicy {
    pub mode: AccessMode,
    /// `viewer` or `editor`: what an `open` space gives on first access.
    pub default_role: Role,
    /// `open` mode: when not empty, only verified e-mails of these domains get in.
    pub allowed_email_domains: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SpaceSettings {
    pub oidc: OidcSettings,
    pub smtp: SmtpSettings,
    pub access: AccessPolicy,
}

fn settings_of(state: &AppState, s: space::Model) -> SpaceSettings {
    SpaceSettings {
        oidc: OidcSettings {
            redirect_uri: redirect_uri(&state.hosts, &s.slug),
            issuer: s.oidc_issuer,
            client_id: s.oidc_client_id,
            client_secret_set: !s.oidc_client_secret.is_empty(),
        },
        smtp: SmtpSettings {
            smtp_set: s.smtp_url.is_some(),
            from: s.smtp_from,
        },
        access: AccessPolicy {
            mode: s.access_mode,
            default_role: s.default_role,
            allowed_email_domains: s.allowed_email_domains,
        },
    }
}

async fn load(state: &AppState, scope: &UserOwner) -> Result<space::Model, AppError> {
    space::Entity::find_by_id(scope.space_id)
        .one(&state.db)
        .await?
        .ok_or(AppError::NotFound)
}

async fn save(
    state: &AppState,
    active: space::ActiveModel,
) -> Result<Json<SpaceSettings>, AppError> {
    let s = active.update(&state.db).await?;
    state.oidc.forget(s.id);
    Ok(Json(settings_of(state, s)))
}

fn unchanged(id: uuid::Uuid) -> space::ActiveModel {
    space::ActiveModel {
        id: Unchanged(id),
        ..Default::default()
    }
}

/// Whether the provider at `cfg.issuer` answers discovery as that issuer,
/// with endpoints the egress rule allows (`allow_private`:
/// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`).
pub async fn check_discovery(cfg: OidcConfig, allow_private: bool) -> anyhow::Result<()> {
    Oidc::new(cfg, String::new(), allow_private)?.check().await
}

#[utoipa::path(
    operation_id = "get_space_settings",
    get, path = "/api/space/settings", tag = "settings",
    responses(
        (status = 200, description = "The space's settings (owner, not API tokens)", body = SpaceSettings),
        (status = 403, description = "`forbidden`", body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<Json<SpaceSettings>, AppError> {
    let s = load(&state, &scope).await?;
    Ok(Json(settings_of(&state, s)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetOidc {
    pub issuer: String,
    pub client_id: String,
    /// Omitted or empty: keep the stored secret.
    pub client_secret: Option<String>,
}

#[utoipa::path(
    operation_id = "set_oidc_settings",
    put, path = "/api/space/settings/oidc", tag = "settings", request_body = SetOidc,
    responses(
        (status = 200, description = "Saved after a successful discovery of the issuer (owner, \
            not API tokens). A changed issuer ends the sessions of the old issuer's users (the \
            caller's too); they can no longer log in", body = SpaceSettings),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`issuer`, `client_id`, `client_secret`) or \
            `oidc_discovery_failed`", body = ErrorBody),
    )
)]
pub async fn set_oidc(
    State(state): State<AppState>,
    scope: UserOwner,
    Body(body): Body<SetOidc>,
) -> Result<Json<SpaceSettings>, AppError> {
    let issuer = body.issuer.trim().to_string();
    if !oidc::issuer_is_valid(&issuer, state.allow_private_endpoints) {
        return Err(AppError::field("issuer", "invalid"));
    }
    let client_id = extract::text("client_id", &body.client_id, CLIENT_ID_MAX)?;
    let secret = match body.client_secret.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => Some(extract::text("client_secret", s, SECRET_MAX)?),
        _ => None,
    };
    let cfg = OidcConfig {
        issuer: issuer.clone(),
        client_id: client_id.clone(),
        client_secret: Secret::new(secret.clone().unwrap_or_default()),
    };
    if let Err(e) = check_discovery(cfg, state.allow_private_endpoints).await {
        tracing::warn!(error = %format!("{e:#}"), "OIDC discovery failed");
        return Err(AppError::Unprocessable("oidc_discovery_failed"));
    }
    let mut active = unchanged(scope.space_id);
    active.oidc_issuer = Set(issuer);
    active.oidc_client_id = Set(client_id);
    if let Some(secret) = secret {
        let sealed = state
            .key
            .encrypt(scope.space_id, Field::OidcClientSecret, &secret)?;
        active.oidc_client_secret = Set(sealed);
    }
    let old = load(&state, &scope).await?;
    let txn = state.db.begin().await?;
    let s = active.update(&txn).await?;
    if s.oidc_issuer != old.oidc_issuer {
        session::delete_of_issuer(&txn, s.id, &old.oidc_issuer).await?;
    }
    txn.commit().await?;
    state.oidc.forget(s.id);
    Ok(Json(settings_of(&state, s)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetSmtp {
    /// `smtp://` / `smtps://user:pass@host:port`; omitted or empty: keep the stored URL.
    pub url: Option<String>,
    /// Sender: `Analysis <noreply@example.com>` or a bare address.
    pub from: String,
}

#[utoipa::path(
    operation_id = "set_smtp_settings",
    put, path = "/api/space/settings/smtp", tag = "settings", request_body = SetSmtp,
    responses(
        (status = 200, description = "Saved (owner, not API tokens)", body = SpaceSettings),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`url`: `invalid` / `required`, `from`)", body = ErrorBody),
    )
)]
pub async fn set_smtp(
    State(state): State<AppState>,
    scope: UserOwner,
    Body(body): Body<SetSmtp>,
) -> Result<Json<SpaceSettings>, AppError> {
    let from = body.from.trim().to_string();
    if !mail::from_is_valid(&from) {
        return Err(AppError::field("from", "invalid"));
    }
    let mut active = unchanged(scope.space_id);
    match body.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) if mail::url_is_valid(url) => {
            let sealed = state.key.encrypt(scope.space_id, Field::SmtpUrl, url)?;
            active.smtp_url = Set(Some(sealed));
        }
        Some(_) => return Err(AppError::field("url", "invalid")),
        None if load(&state, &scope).await?.smtp_url.is_some() => {}
        None => return Err(AppError::field("url", "required")),
    }
    active.smtp_from = Set(Some(from));
    save(&state, active).await
}

#[utoipa::path(
    operation_id = "clear_smtp_settings",
    delete, path = "/api/space/settings/smtp", tag = "settings",
    responses(
        (status = 204, description = "SMTP removed: invitation links are only shown (owner, not API tokens)"),
        (status = 403, description = "`forbidden`", body = ErrorBody),
    )
)]
pub async fn clear_smtp(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<StatusCode, AppError> {
    let mut active = unchanged(scope.space_id);
    active.smtp_url = Set(None);
    active.smtp_from = Set(None);
    active.update(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "test_smtp",
    post, path = "/api/space/settings/smtp/test", tag = "settings",
    responses(
        (status = 204, description = "A test e-mail went to the caller's address (owner, not API tokens)"),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`smtp_not_configured`, `no_email` (the caller's account \
            has no e-mail verified by the provider) or `smtp_failed` (the cause is logged; also an \
            SMTP host refused by the egress rule)", body = ErrorBody),
        (status = 503, description = "`unavailable`: the stored SMTP URL cannot be decrypted \
            (`ANALYSIS__SECRET_KEY` lost or changed)", body = ErrorBody),
    )
)]
pub async fn test_smtp(
    State(state): State<AppState>,
    scope: UserOwner,
) -> Result<StatusCode, AppError> {
    let s = load(&state, &scope).await?;
    let me = user::Entity::find_by_id(scope.user_id)
        .one(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    // An unverified address may be anyone's: no mail from this space's server to it.
    let to = me
        .email
        .filter(|_| me.email_verified)
        .ok_or(AppError::Unprocessable("no_email"))?;
    let mailer =
        mail::mailer_of(&state, &s)?.ok_or(AppError::Unprocessable("smtp_not_configured"))?;
    if let Err(e) = mailer.send(mail::test_mail(&to, &s.name)).await {
        tracing::warn!(space = %s.slug, error = %format!("{e:#}"), "test e-mail failed");
        return Err(AppError::Unprocessable("smtp_failed"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "set_access_policy",
    put, path = "/api/space/settings/access", tag = "settings", request_body = AccessPolicy,
    responses(
        (status = 200, description = "Saved (owner, not API tokens); applies from each user's \
            next login", body = SpaceSettings),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`default_role`, `allowed_email_domains`)", body = ErrorBody),
    )
)]
pub async fn set_access(
    State(state): State<AppState>,
    scope: UserOwner,
    Body(body): Body<AccessPolicy>,
) -> Result<Json<SpaceSettings>, AppError> {
    let mut active = unchanged(scope.space_id);
    active.access_mode = Set(body.mode);
    active.default_role = Set(access::check_default_role(body.default_role)?);
    active.allowed_email_domains = Set(access::normalize_domains(&body.allowed_email_domains)?);
    save(&state, active).await
}
