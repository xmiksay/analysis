//! Who gets in at login: a pending owner grant (verified e-mail), then the
//! space's access policy. `invite_only` gives nothing (access comes from an
//! invitation); `open` gives the default role to a user without one, limited
//! to verified e-mails of the allowed domains when the list is not empty;
//! `idp` sets the role from the ID token's `roles` claim on every login.

use anyhow::Context as _;
use chrono::{TimeDelta, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, DeriveActiveEnum, EntityTrait, EnumIter,
    QueryFilter, Set,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::session;
use crate::entity::{owner_grant, space, user};
use crate::error::AppError;
use crate::space::members;
use crate::space::role::Role;

/// At most this many allowed e-mail domains per space.
pub const DOMAINS_MAX: usize = 50;
/// A pending owner grant is consumable this long after it was created (or renewed).
pub const OWNER_GRANT_TTL: TimeDelta = TimeDelta::days(7);

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema, EnumIter, DeriveActiveEnum,
)]
#[serde(rename_all = "snake_case")]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
pub enum AccessMode {
    /// Access only through an invitation (or an owner grant).
    InviteOnly,
    /// Anyone who can log in through the space's provider (and passes the domain list).
    Open,
    /// The IdP decides: the role is the ID token's `roles` claim, synced at each
    /// login; members cannot be managed in the app.
    Idp,
}

/// The role of an ID token's `roles` claim: the highest of the values that
/// name a role exactly (`viewer`, `editor`, `admin`, `owner`); others are ignored.
pub fn idp_role(roles: &[String]) -> Option<Role> {
    let parse = |r: &str| match r {
        "viewer" => Some(Role::Viewer),
        "editor" => Some(Role::Editor),
        "admin" => Some(Role::Admin),
        "owner" => Some(Role::Owner),
        _ => None,
    };
    roles.iter().filter_map(|r| parse(r)).max()
}

/// Refuses member management in a space whose roles come from the IdP.
pub fn check_managed_here(mode: AccessMode) -> Result<(), AppError> {
    match mode {
        AccessMode::Idp => Err(AppError::Conflict("managed_by_idp")),
        AccessMode::InviteOnly | AccessMode::Open => Ok(()),
    }
}

/// `email`'s domain is in `domains` (empty: anyone), and the provider verified it.
pub fn email_allowed(domains: &[String], email: Option<&str>, verified: bool) -> bool {
    if domains.is_empty() {
        return true;
    }
    let domain = email.and_then(|e| e.rsplit_once('@')).map(|(_, d)| d);
    verified && domain.is_some_and(|d| domains.iter().any(|x| x.eq_ignore_ascii_case(d)))
}

/// The role an `open` space gives a user without one at login.
pub fn open_role(space: &space::Model, email: Option<&str>, verified: bool) -> Option<Role> {
    (space.access_mode == AccessMode::Open
        && email_allowed(&space.allowed_email_domains, email, verified))
    .then_some(space.default_role)
}

/// The default role of an `open` space: viewer or editor.
pub fn check_default_role(role: Role) -> Result<Role, AppError> {
    match role {
        Role::Viewer | Role::Editor => Ok(role),
        _ => Err(AppError::field("default_role", "invalid")),
    }
}

/// Trimmed, lowercase, deduplicated DNS names (`example.com`, no `@`, no wildcard).
pub fn normalize_domains(raw: &[String]) -> Result<Vec<String>, AppError> {
    let invalid = || AppError::field("allowed_email_domains", "invalid");
    if raw.len() > DOMAINS_MAX {
        return Err(AppError::field("allowed_email_domains", "too_long"));
    }
    let mut out: Vec<String> = Vec::new();
    for d in raw {
        let d = d.trim().to_ascii_lowercase();
        let label_ok = |l: &str| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        if d.len() > 253 || !d.contains('.') || !d.split('.').all(label_ok) {
            return Err(invalid());
        }
        if !out.contains(&d) {
            out.push(d);
        }
    }
    Ok(out)
}

/// The role `user` should have after this login, or `None` for no change.
fn target_role(
    space: &space::Model,
    user: &user::Model,
    granted: bool,
    roles: &[String],
) -> Option<Option<Role>> {
    if granted {
        // Break-glass in `idp` mode too: owner until the next login re-syncs.
        return (user.role < Some(Role::Owner)).then_some(Some(Role::Owner));
    }
    match space.access_mode {
        AccessMode::Idp => {
            let role = idp_role(roles);
            (role != user.role).then_some(role)
        }
        AccessMode::Open | AccessMode::InviteOnly if user.role.is_none() => {
            open_role(space, user.email.as_deref(), user.email_verified).map(Some)
        }
        AccessMode::Open | AccessMode::InviteOnly => None,
    }
}

/// Applies the owner grant and the access policy to `user` right after a
/// login (`roles`: the ID token's claim). Outside `idp` mode it never lowers a
/// role. In `idp` mode a lower role drops the user's grants above it, like a
/// demotion; no role also ends their sessions (the IdP is the authority, the
/// last-owner rule does not apply).
pub async fn on_login(
    txn: &DatabaseTransaction,
    space: &space::Model,
    user: user::Model,
    roles: &[String],
) -> anyhow::Result<user::Model> {
    let granted = match (&user.email, user.email_verified) {
        (Some(email), true) => {
            owner_grant::Entity::delete_many()
                .filter(owner_grant::Column::SpaceId.eq(space.id))
                .filter(owner_grant::Column::Email.eq(email.to_lowercase()))
                .filter(owner_grant::Column::CreatedAt.gt(Utc::now() - OWNER_GRANT_TTL))
                .exec(txn)
                .await
                .context("consume owner grant")?
                .rows_affected
                > 0
        }
        _ => false,
    };
    let Some(role) = target_role(space, &user, granted, roles) else {
        return Ok(user);
    };
    if role < user.role {
        members::lock_space(txn, space.id).await?;
        members::drop_grants(txn, space.id, user.id, role).await?;
        if role.is_none() {
            session::delete_all(txn, user.id).await?;
        }
    }
    let mut active: user::ActiveModel = user.into();
    active.role = Set(role);
    let user = active.update(txn).await.context("set role at login")?;
    tracing::info!(
        space = %space.slug, user = %user.id, role = role.map(Role::as_str), granted,
        "role set at login"
    );
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domains(d: &[&str]) -> Vec<String> {
        d.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_domain_list_admits_anyone() {
        assert!(email_allowed(&[], None, false));
        assert!(email_allowed(&[], Some("a@x.cz"), false));
    }

    #[test]
    fn domain_list_needs_a_verified_matching_email() {
        let d = domains(&["acme.cz"]);
        assert!(email_allowed(&d, Some("a@acme.cz"), true));
        assert!(email_allowed(&d, Some("a@ACME.cz"), true));
        assert!(!email_allowed(&d, Some("a@acme.cz"), false), "unverified");
        assert!(!email_allowed(&d, Some("a@sub.acme.cz"), true), "exact");
        assert!(!email_allowed(&d, Some("a@evilacme.cz"), true));
        assert!(!email_allowed(&d, Some("a@acme.cz@evil.com"), true));
        assert!(!email_allowed(&d, None, true));
    }

    #[test]
    fn domains_are_normalized_and_validated() {
        assert_eq!(
            normalize_domains(&domains(&[" Acme.CZ ", "acme.cz", "x-y.example.com"]))
                .expect("valid"),
            domains(&["acme.cz", "x-y.example.com"])
        );
        for bad in [
            "acme",
            "*.acme.cz",
            "a@acme.cz",
            "-a.cz",
            "a..cz",
            "",
            "a b.cz",
        ] {
            assert!(normalize_domains(&domains(&[bad])).is_err(), "{bad}");
        }
        let many: Vec<String> = (0..=DOMAINS_MAX).map(|i| format!("d{i}.cz")).collect();
        assert!(normalize_domains(&many).is_err());
    }

    #[test]
    fn idp_roles_map_exactly_and_the_highest_wins() {
        assert_eq!(idp_role(&domains(&["viewer"])), Some(Role::Viewer));
        assert_eq!(
            idp_role(&domains(&["editor", "owner", "admin"])),
            Some(Role::Owner)
        );
        assert_eq!(
            idp_role(&domains(&["admin", "unknown", "superuser"])),
            Some(Role::Admin)
        );
        for none in [&[][..], &["Admin", "OWNER", " editor", "guest"][..]] {
            assert_eq!(idp_role(&domains(none)), None, "{none:?}");
        }
    }

    #[test]
    fn member_management_is_refused_in_idp_mode() {
        assert!(check_managed_here(AccessMode::InviteOnly).is_ok());
        assert!(check_managed_here(AccessMode::Open).is_ok());
        assert!(matches!(
            check_managed_here(AccessMode::Idp),
            Err(AppError::Conflict("managed_by_idp"))
        ));
    }

    #[test]
    fn default_role_is_viewer_or_editor() {
        assert!(check_default_role(Role::Viewer).is_ok());
        assert!(check_default_role(Role::Editor).is_ok());
        assert!(check_default_role(Role::Admin).is_err());
        assert!(check_default_role(Role::Owner).is_err());
    }
}
