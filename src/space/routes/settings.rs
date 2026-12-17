//! `/api/space/settings…`: a space's own settings (OIDC provider, SMTP, access
//! policy). Owners only, people only (not API tokens). Secrets are write-only:
//! responses say only whether one is set. Rules: `service::settings`.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::app::AppState;
use crate::auth::clients::redirect_uri;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::mail;
use crate::space::access::AccessMode;
use crate::space::repo::SpaceModel;
use crate::space::role::Role;
use crate::space::scope::UserOwner;
use crate::space::service::{self, settings};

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

fn settings_of(state: &AppState, s: SpaceModel) -> SpaceSettings {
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
    let s = service::load(&state.db, scope.space_id).await?;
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
    let input = settings::OidcInput {
        issuer: &body.issuer,
        client_id: &body.client_id,
        client_secret: body.client_secret.as_deref(),
    };
    let s = settings::set_oidc(
        &state.db,
        &state.key,
        state.allow_private_endpoints,
        scope.space_id,
        input,
    )
    .await?;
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
    let s = settings::set_smtp(
        &state.db,
        &state.key,
        scope.space_id,
        body.url.as_deref(),
        &body.from,
    )
    .await?;
    state.oidc.forget(s.id);
    Ok(Json(settings_of(&state, s)))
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
    settings::clear_smtp(&state.db, scope.space_id).await?;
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
    let (s, to) = settings::smtp_test_target(&state.db, scope.space_id, scope.user_id).await?;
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
    let s = settings::set_access(
        &state.db,
        scope.space_id,
        body.mode,
        body.default_role,
        &body.allowed_email_domains,
    )
    .await?;
    state.oidc.forget(s.id);
    Ok(Json(settings_of(&state, s)))
}
