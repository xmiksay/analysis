//! `analysis space …` — the instance admin's commands: create a space, and
//! recover one (OIDC settings, owner grants, the access mode). Creating a space
//! is not possible over HTTP. Each function returns the text to print.

use anyhow::{Context, Result, bail};
use chrono::Utc;
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, Set, TransactionTrait, Unchanged,
};
use uuid::Uuid;

use crate::auth::clients::redirect_uri;
use crate::auth::oidc::{self, OidcConfig};
use crate::auth::session;
use crate::crypto::{Field, SecretKey};
use crate::entity::{owner_grant, space, user};
use crate::extract;
use crate::host::Hosts;
use crate::space::access::{self, AccessMode, OWNER_GRANT_TTL};
use crate::space::role::Role;
use crate::space::settings::check_discovery;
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

/// A pending owner grant: the next login with `email`, verified, within
/// [`OWNER_GRANT_TTL`] becomes owner. Granting again renews it.
async fn grant_owner(db: &impl ConnectionTrait, space_id: Uuid, email: &str) -> Result<()> {
    owner_grant::Entity::insert(owner_grant::ActiveModel {
        space_id: Set(space_id),
        email: Set(email.to_string()),
        created_at: Set(Utc::now()),
    })
    .on_conflict(
        OnConflict::columns([owner_grant::Column::SpaceId, owner_grant::Column::Email])
            .update_column(owner_grant::Column::CreatedAt)
            .to_owned(),
    )
    .exec(db)
    .await
    .context("insert owner grant")?;
    Ok(())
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
    if find(db, slug).await?.is_some() {
        bail!("space {slug:?} already exists");
    }
    check_oidc(oidc, skip_check, allow_private).await?;

    let id = Uuid::new_v4();
    let txn = db.begin().await.context("begin")?;
    let s = space::ActiveModel {
        id: Set(id),
        slug: Set(slug.to_string()),
        name: Set(name),
        oidc_issuer: Set(oidc.issuer.clone()),
        oidc_client_id: Set(oidc.client_id.trim().to_string()),
        oidc_client_secret: Set(key.encrypt(
            id,
            Field::OidcClientSecret,
            oidc.client_secret.expose().trim(),
        )?),
        smtp_url: Set(None),
        smtp_from: Set(None),
        access_mode: Set(AccessMode::InviteOnly),
        default_role: Set(Role::Viewer),
        allowed_email_domains: Set(Vec::new()),
        created_at: Set(Utc::now()),
    }
    .insert(&txn)
    .await
    .context("insert space")?;
    grant_owner(&txn, s.id, &email).await?;
    txn.commit().await.context("commit")?;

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
    let txn = db.begin().await.context("begin")?;
    space::ActiveModel {
        id: Unchanged(s.id),
        oidc_issuer: Set(oidc.issuer.clone()),
        oidc_client_id: Set(oidc.client_id.trim().to_string()),
        oidc_client_secret: Set(key.encrypt(
            s.id,
            Field::OidcClientSecret,
            oidc.client_secret.expose().trim(),
        )?),
        ..Default::default()
    }
    .update(&txn)
    .await
    .context("update space")?;
    let ended = if changed_issuer {
        session::delete_of_issuer(&txn, s.id, &s.oidc_issuer).await?
    } else {
        0
    };
    txn.commit().await.context("commit")?;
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
    grant_owner(db, s.id, &email).await?;
    Ok(grant_note(&email))
}

/// The space's pending owner grants with their expiry, one per line.
pub async fn list_owners(db: &DatabaseConnection, slug: &str) -> Result<String> {
    let s = existing(db, slug).await?;
    let grants = owner_grant::Entity::find()
        .filter(owner_grant::Column::SpaceId.eq(s.id))
        .order_by_asc(owner_grant::Column::Email)
        .all(db)
        .await
        .context("list owner grants")?;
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
    let res = owner_grant::Entity::delete_many()
        .filter(owner_grant::Column::SpaceId.eq(s.id))
        .filter(owner_grant::Column::Email.eq(&email))
        .exec(db)
        .await
        .context("delete owner grant")?;
    if res.rows_affected == 0 {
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
    let mut active = space::ActiveModel {
        id: Unchanged(s.id),
        access_mode: Set(mode),
        ..Default::default()
    };
    if let Some(role) = default_role {
        let role = access::check_default_role(role)
            .map_err(|_| anyhow::anyhow!("--default-role must be viewer or editor"))?;
        active.default_role = Set(role);
    }
    if let Some(domains) = domains {
        let domains = access::normalize_domains(&domains).map_err(|_| {
            anyhow::anyhow!("--allowed-domain must be DNS names like example.com (at most 50)")
        })?;
        active.allowed_email_domains = Set(domains);
    }
    let s = active.update(db).await.context("update space")?;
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
    let spaces = space::Entity::find()
        .order_by_asc(space::Column::Slug)
        .all(db)
        .await
        .context("list spaces")?;
    let mut out = String::new();
    for s in spaces {
        let members = user::Entity::find()
            .filter(user::Column::SpaceId.eq(s.id))
            .filter(user::Column::Role.is_not_null())
            .count(db)
            .await
            .context("count members")?;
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
    space::Entity::delete_by_id(s.id)
        .exec(db)
        .await
        .context("delete space")?;
    Ok(format!("deleted space {slug}\n"))
}

async fn find(db: &DatabaseConnection, slug: &str) -> Result<Option<space::Model>> {
    space::Entity::find()
        .filter(space::Column::Slug.eq(slug))
        .one(db)
        .await
        .context("look up space")
}

async fn existing(db: &DatabaseConnection, slug: &str) -> Result<space::Model> {
    find(db, slug)
        .await?
        .with_context(|| format!("no space {slug:?}"))
}
