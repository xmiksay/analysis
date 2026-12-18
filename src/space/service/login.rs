//! The owner grant and the access policy, applied right after a login.

use anyhow::Context as _;
use chrono::Utc;
use sea_orm::DatabaseTransaction;

use crate::auth::service as auth;
use crate::space::access::{OWNER_GRANT_TTL, target_role};
use crate::space::repo::{SpaceModel, UserModel, grants, users};
use crate::space::role::Role;
use crate::space::service::members;

/// Applies the owner grant and the access policy to `user` right after a
/// login (`roles`: the ID token's claim). Outside `idp` mode it never lowers a
/// role. In `idp` mode a lower role drops the user's grants above it, like a
/// demotion; no role also ends their sessions (the IdP is the authority, the
/// last-owner rule does not apply).
pub async fn on_login(
    txn: &DatabaseTransaction,
    space: &SpaceModel,
    user: UserModel,
    roles: &[String],
) -> anyhow::Result<UserModel> {
    let granted = match (&user.email, user.email_verified) {
        (Some(email), true) => {
            let after = Utc::now() - OWNER_GRANT_TTL;
            grants::consume(txn, space.id, &email.to_lowercase(), after)
                .await
                .context("consume owner grant")?
                > 0
        }
        _ => false,
    };
    let Some(role) = target_role(space, &user, granted, roles) else {
        return Ok(user);
    };
    if role < user.role {
        crate::space::service::lock(txn, space.id).await?;
        members::drop_grants(txn, space.id, user.id, role).await?;
        if role.is_none() {
            auth::end_sessions_of_user(txn, user.id).await?;
        }
    }
    let user = users::set_role(txn, user, role)
        .await
        .context("set role at login")?;
    tracing::info!(
        space = %space.slug, user = %user.id, role = role.map(Role::as_str), granted,
        "role set at login"
    );
    Ok(user)
}
