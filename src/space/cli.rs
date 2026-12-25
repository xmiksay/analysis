//! `analysis space …` — the instance admin's commands: create a space, and
//! recover one (OIDC settings, owner grants, the access mode), the series
//! connectors' API keys. Creating a space
//! is not possible over HTTP. Each function validates its flags, calls
//! `service::admin` and returns the text to print.

use anyhow::{Context, Result, bail};
use chrono::Utc;
use sea_orm::DatabaseConnection;

use crate::auth::clients::redirect_uri;
use crate::auth::oidc::{self, OidcConfig};
use crate::connectors::Provider;
use crate::crypto::SecretKey;
use crate::domain::authors::Author;
use crate::extract;
use crate::host::Hosts;
use crate::space::access::{self, AccessMode, OWNER_GRANT_TTL};
use crate::space::role::Role;
use crate::space::service::admin::{self, existing};
use crate::space::service::connector_keys;
use crate::space::service::settings::check_discovery;
use crate::space::{NAME_MAX, slug};

/// Validates the OIDC settings and, unless `skip_check`, the provider's
/// discovery (`allow_private`: `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`).
async fn check_oidc(cfg: &OidcConfig, skip_check: bool, allow_private: bool) -> Result<()> {
    if !oidc::issuer_is_valid(&cfg.issuer, allow_private) {
        bail!(
            "--oidc-issuer must be an https URL of a public host without query (http on \
             localhost and private addresses only with ANALYSIS__ALLOW_PRIVATE_ENDPOINTS=true)"
        );
    }
    if cfg.client_id.trim().is_empty() || cfg.client_secret.expose().trim().is_empty() {
        bail!("the OIDC client id and secret must not be empty");
    }
    if !skip_check {
        check_discovery(cfg.clone(), allow_private).await.context(
            "OIDC discovery failed (check the issuer; --skip-oidc-check to save it anyway)",
        )?;
    }
    Ok(())
}

fn owner_email(raw: &str) -> Result<String> {
    extract::email(raw)
        .map(|e| e.to_lowercase())
        .map_err(|_| anyhow::anyhow!("--owner-email / --email is not an e-mail address"))
}

fn grant_note(email: &str) -> String {
    format!(
        "pending owner: {email} — the first login with this e-mail, verified by the provider, \
         within {} days becomes owner\n",
        OWNER_GRANT_TTL.num_days()
    )
}

/// What `space create` is given.
pub struct NewSpace<'a> {
    pub slug: &'a str,
    pub name: &'a str,
    pub oidc: &'a OidcConfig,
    pub owner_email: &'a str,
    /// Do not fetch the provider's discovery document (offline setup).
    pub skip_oidc_check: bool,
    /// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.
    pub allow_private_endpoints: bool,
}

/// Creates the space with its OIDC provider and a pending owner grant.
pub async fn create(
    db: &DatabaseConnection,
    hosts: &Hosts,
    key: &SecretKey,
    new: NewSpace<'_>,
) -> Result<String> {
    let NewSpace {
        slug,
        name,
        oidc,
        owner_email: owner,
        skip_oidc_check: skip_check,
        allow_private_endpoints: allow_private,
    } = new;
    if let Err(reason) = slug::validate(slug) {
        bail!("invalid slug {slug:?}: {reason} (3–40 chars of a-z, 0-9, '-', not at either end)");
    }
    let name = extract::text("name", name, NAME_MAX)
        .map_err(|_| anyhow::anyhow!("--name must be 1–{NAME_MAX} characters"))?;
    let email = owner_email(owner)?;
    if admin::find(db, slug).await?.is_some() {
        bail!("space {slug:?} already exists");
    }
    check_oidc(oidc, skip_check, allow_private).await?;
    let s = admin::create(db, key, slug, name, oidc, &email).await?;

    Ok(format!(
        "created space {} ({})\nregister this redirect URI at the provider: {}\n{}",
        s.slug,
        hosts.space_url(&s.slug),
        redirect_uri(hosts, &s.slug),
        grant_note(&email)
    ))
}

/// What `space oidc set` is given.
pub struct SetOidc<'a> {
    pub slug: &'a str,
    pub oidc: &'a OidcConfig,
    pub skip_oidc_check: bool,
    pub allow_private_endpoints: bool,
}

/// Replaces the space's OIDC settings (recovery from a broken configuration).
/// A changed issuer ends the sessions of the old issuer's users.
pub async fn set_oidc(
    db: &DatabaseConnection,
    hosts: &Hosts,
    key: &SecretKey,
    set: SetOidc<'_>,
) -> Result<String> {
    let SetOidc {
        slug,
        oidc,
        skip_oidc_check,
        allow_private_endpoints,
    } = set;
    let s = existing(db, slug).await?;
    check_oidc(oidc, skip_oidc_check, allow_private_endpoints).await?;
    let changed_issuer = s.oidc_issuer != oidc.issuer;
    let ended = admin::set_oidc(db, key, &s, oidc).await?;
    let mut out = format!(
        "updated the OIDC settings of {slug}\nredirect URI: {}\n",
        redirect_uri(hosts, slug)
    );
    if changed_issuer {
        out.push_str(&format!(
            "the issuer changed: users of the old provider can no longer log in (their \
             memberships stay; {ended} open sessions ended); add an owner with `space owner add` \
             if needed\n"
        ));
    }
    Ok(out)
}

/// Adds a pending owner grant (recovery when no owner can log in).
pub async fn add_owner(db: &DatabaseConnection, slug: &str, email: &str) -> Result<String> {
    let s = existing(db, slug).await?;
    let email = owner_email(email)?;
    admin::grant_owner(db, s.id, &email).await?;
    Ok(grant_note(&email))
}

/// The space's pending owner grants with their expiry, one per line.
pub async fn list_owners(db: &DatabaseConnection, slug: &str) -> Result<String> {
    let s = existing(db, slug).await?;
    let grants = admin::owner_grants(db, s.id).await?;
    let now = Utc::now();
    let mut out = String::new();
    for g in grants {
        let expires = g.created_at + OWNER_GRANT_TTL;
        let state = if expires > now { "expires" } else { "expired" };
        out.push_str(&format!(
            "{}\t{state} {}\n",
            g.email,
            expires.format("%Y-%m-%d %H:%M UTC")
        ));
    }
    if out.is_empty() {
        out.push_str("no pending owner grants\n");
    }
    Ok(out)
}

/// Deletes the pending owner grant of `email`.
pub async fn revoke_owner(db: &DatabaseConnection, slug: &str, email: &str) -> Result<String> {
    let s = existing(db, slug).await?;
    let email = owner_email(email)?;
    if !admin::revoke_owner(db, s.id, &email).await? {
        bail!("{slug} has no pending owner grant for {email}");
    }
    Ok(format!("revoked the pending owner grant of {email}\n"))
}

/// Sets the access mode; the default role and the domain list change only when given.
pub async fn set_mode(
    db: &DatabaseConnection,
    slug: &str,
    mode: AccessMode,
    default_role: Option<Role>,
    domains: Option<Vec<String>>,
) -> Result<String> {
    let s = existing(db, slug).await?;
    let default_role = default_role
        .map(|role| {
            access::check_default_role(role)
                .map_err(|_| anyhow::anyhow!("--default-role must be viewer or editor"))
        })
        .transpose()?;
    let domains = domains
        .map(|domains| {
            access::normalize_domains(&domains).map_err(|_| {
                anyhow::anyhow!("--allowed-domain must be DNS names like example.com (at most 50)")
            })
        })
        .transpose()?;
    let s = admin::set_mode(db, s.id, mode, default_role, domains).await?;
    Ok(format!(
        "{slug}: mode {}, default role {}, allowed domains [{}]\n",
        serde_json::to_value(s.access_mode)?
            .as_str()
            .unwrap_or_default(),
        s.default_role.as_str(),
        s.allowed_email_domains.join(", ")
    ))
}

/// One line per space: slug, member count, access mode, name.
pub async fn list(db: &DatabaseConnection) -> Result<String> {
    let mut out = String::new();
    for (s, members) in admin::list(db).await? {
        let mode = serde_json::to_value(s.access_mode)?;
        out.push_str(&format!(
            "{}\t{members} members\t{}\t{}\n",
            s.slug,
            mode.as_str().unwrap_or_default(),
            s.name
        ));
    }
    if out.is_empty() {
        out.push_str("no spaces\n");
    }
    Ok(out)
}

/// Deletes the space and everything in it; refuses without `yes`.
pub async fn delete(db: &DatabaseConnection, slug: &str, yes: bool) -> Result<String> {
    let s = existing(db, slug).await?;
    if !yes {
        bail!("deleting {slug:?} removes all its data: repeat with --yes");
    }
    admin::delete(db, s.id).await?;
    Ok(format!("deleted space {slug}\n"))
}

/// The keyed provider named `name` (`fred`, `arad`, `tiingo`, `twelvedata`).
fn keyed_provider(name: &str) -> Result<Provider> {
    connector_keys::keyed(name).with_context(|| {
        let all: Vec<_> = connector_keys::keyed_all().map(Provider::as_str).collect();
        format!("unknown provider {name:?} (one of: {})", all.join(", "))
    })
}

/// Stores the space's API key of a connector provider (encrypted).
pub async fn set_connector_key(
    db: &DatabaseConnection,
    key: &SecretKey,
    slug: &str,
    provider: &str,
    secret: &str,
) -> Result<String> {
    let s = existing(db, slug).await?;
    let provider = keyed_provider(provider)?;
    let Ok(secret) = connector_keys::check_key(secret) else {
        bail!("the key must be 8–500 printable ASCII characters without spaces");
    };
    let (_, due) = connector_keys::set(db, key, s.id, provider, secret, Author::cli()).await?;
    Ok(format!(
        "stored the {} key of {slug}; {due} series that failed for their key sync at the \
         worker's next round (within a minute), the others at their next daily run\n",
        provider.as_str()
    ))
}

/// Deletes the space's API key of a connector provider.
pub async fn unset_connector_key(
    db: &DatabaseConnection,
    slug: &str,
    provider: &str,
) -> Result<String> {
    let s = existing(db, slug).await?;
    let provider = keyed_provider(provider)?;
    if !connector_keys::unset(db, s.id, provider).await? {
        bail!("{slug} has no {} key", provider.as_str());
    }
    Ok(format!(
        "deleted the {} key of {slug}; its series fail with key_missing\n",
        provider.as_str()
    ))
}

/// The providers the space has a key of, one per line (never the keys).
pub async fn list_connector_keys(db: &DatabaseConnection, slug: &str) -> Result<String> {
    let s = existing(db, slug).await?;
    let names = connector_keys::names(db, s.id).await?;
    if names.is_empty() {
        return Ok("no connector keys\n".into());
    }
    Ok(names.into_iter().map(|n| n + "\n").collect())
}
