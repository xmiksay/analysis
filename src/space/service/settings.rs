//! A space's own settings: its OIDC provider, SMTP and access policy. Secrets
//! are stored encrypted and never returned. The caller drops the space's cached
//! OIDC client after a change.

use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use crate::auth::oidc::{self, Oidc, OidcConfig};
use crate::auth::service as auth;
use crate::config::Secret;
use crate::crypto::{Field, SecretKey};
use crate::error::AppError;
use crate::extract;
use crate::mail;
use crate::space::access::{self, AccessMode};
use crate::space::repo::{self, SpaceModel, SpaceUpdate, users};
use crate::space::role::Role;
use crate::space::service::load;

const CLIENT_ID_MAX: usize = 200;
const SECRET_MAX: usize = 2000;

/// Whether the provider at `cfg.issuer` answers discovery as that issuer,
/// with endpoints the egress rule allows (`allow_private`:
/// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`).
pub async fn check_discovery(cfg: OidcConfig, allow_private: bool) -> anyhow::Result<()> {
    Oidc::new(cfg, String::new(), allow_private)?.check().await
}

/// What `set_oidc` is given (raw, from the client).
pub struct OidcInput<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// `None` or empty: keep the stored secret.
    pub client_secret: Option<&'a str>,
}

/// Saves the OIDC settings after a successful discovery of the issuer. A
/// changed issuer ends the sessions of the old issuer's users.
pub async fn set_oidc(
    db: &DatabaseConnection,
    key: &SecretKey,
    allow_private: bool,
    space_id: Uuid,
    input: OidcInput<'_>,
) -> Result<SpaceModel, AppError> {
    let issuer = input.issuer.trim().to_string();
    if !oidc::issuer_is_valid(&issuer, allow_private) {
        return Err(AppError::field("issuer", "invalid"));
    }
    let client_id = extract::text("client_id", input.client_id, CLIENT_ID_MAX)?;
    let secret = match input.client_secret.map(str::trim) {
        Some(s) if !s.is_empty() => Some(extract::text("client_secret", s, SECRET_MAX)?),
        _ => None,
    };
    let cfg = OidcConfig {
        issuer: issuer.clone(),
        client_id: client_id.clone(),
        client_secret: Secret::new(secret.clone().unwrap_or_default()),
    };
    if let Err(e) = check_discovery(cfg, allow_private).await {
        tracing::warn!(error = %format!("{e:#}"), "OIDC discovery failed");
        return Err(AppError::Unprocessable("oidc_discovery_failed"));
    }
    let mut update = SpaceUpdate {
        oidc_issuer: Some(issuer),
        oidc_client_id: Some(client_id),
        ..Default::default()
    };
    if let Some(secret) = secret {
        update.oidc_client_secret =
            Some(key.encrypt(space_id, Field::OidcClientSecret, &secret)?);
    }
    let old = load(db, space_id).await?;
    let txn = db.begin().await?;
    let s = repo::update(&txn, space_id, update).await?;
    if s.oidc_issuer != old.oidc_issuer {
        auth::end_sessions_of_issuer(&txn, s.id, &old.oidc_issuer).await?;
    }
    txn.commit().await?;
    Ok(s)
}

/// Saves the SMTP settings; `url` `None` or empty keeps the stored URL (one must exist).
pub async fn set_smtp(
    db: &DatabaseConnection,
    key: &SecretKey,
    space_id: Uuid,
    url: Option<&str>,
    from: &str,
) -> Result<SpaceModel, AppError> {
    let from = from.trim().to_string();
    if !mail::from_is_valid(&from) {
        return Err(AppError::field("from", "invalid"));
    }
    let mut update = SpaceUpdate::default();
    match url.map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) if mail::url_is_valid(url) => {
            update.smtp_url = Some(Some(key.encrypt(space_id, Field::SmtpUrl, url)?));
        }
        Some(_) => return Err(AppError::field("url", "invalid")),
        None if load(db, space_id).await?.smtp_url.is_some() => {}
        None => return Err(AppError::field("url", "required")),
    }
    update.smtp_from = Some(Some(from));
    Ok(repo::update(db, space_id, update).await?)
}

pub async fn clear_smtp(db: &DatabaseConnection, space_id: Uuid) -> Result<(), AppError> {
    let update = SpaceUpdate {
        smtp_url: Some(None),
        smtp_from: Some(None),
        ..Default::default()
    };
    repo::update(db, space_id, update).await?;
    Ok(())
}

/// The space and the verified e-mail of `user_id`, the recipient of a test mail
/// (422 `no_email`: an unverified address may be anyone's).
pub async fn smtp_test_target(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<(SpaceModel, String), AppError> {
    let s = load(db, space_id).await?;
    let me = users::by_id(db, user_id).await?.ok_or(AppError::NotFound)?;
    let to = me
        .email
        .filter(|_| me.email_verified)
        .ok_or(AppError::Unprocessable("no_email"))?;
    Ok((s, to))
}

pub async fn set_access(
    db: &DatabaseConnection,
    space_id: Uuid,
    mode: AccessMode,
    default_role: Role,
    domains: &[String],
) -> Result<SpaceModel, AppError> {
    let update = SpaceUpdate {
        access_mode: Some(mode),
        default_role: Some(access::check_default_role(default_role)?),
        allowed_email_domains: Some(access::normalize_domains(domains)?),
        ..Default::default()
    };
    Ok(repo::update(db, space_id, update).await?)
}
