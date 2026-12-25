//! Feed tokens (`af_{prefix}_{secret}`, phase 14 B): a member's named,
//! read-only credential of the space's digest feeds — `GET
//! /feeds/{space}/digests.atom` and `…/widget.json` (`crate::feeds`) — and of
//! nothing else: they are no API tokens, `/api` never accepts one. Only the
//! digest is stored; the secret is shown once, at creation.
//!
//! Every member manages their own; an admin lists and revokes any. A token
//! lives only as long as its member: removal deletes the user row and the
//! foreign key the tokens, losing the role at an `idp` login deletes them
//! ([`super::members::drop_grants`]); a token is also refused while its member
//! has no role, and in `idp` mode on the API tokens' creator rule
//! ([`super::tokens::idp_refusal`]).

use std::collections::HashMap;

use anyhow::Context as _;
use chrono::Utc;
use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use crate::auth::session::TOUCH_EVERY;
use crate::error::AppError;
use crate::extract;
use crate::space::access::AccessMode;
use crate::space::repo::feed_tokens::{self as repo, FeedTokenModel, NewFeedToken};
use crate::space::repo::{SpaceModel, UserModel, users};
use crate::space::role::Role;
use crate::space::service::{members, tokens};
use crate::token;

pub const NAME_MAX: usize = tokens::NAME_MAX;
/// Tokens one member may hold in a space.
pub const PER_MEMBER_MAX: u64 = 20;

/// A live feed token: its id (the rate limit's key) and its space.
#[derive(Clone, Debug)]
pub struct FeedAuth {
    pub token_id: Uuid,
    pub space: SpaceModel,
}

/// The token's space when `token` is a live feed token of the space `slug`.
/// Unknown, malformed, revoked, of another space or of a member without a
/// role: `None` alike (the feeds answer 404, telling nothing apart).
pub async fn authenticate(
    db: &DatabaseConnection,
    token: &str,
    slug: &str,
) -> anyhow::Result<Option<FeedAuth>> {
    let Some(prefix) = token::feed_token_prefix(token) else {
        return Ok(None);
    };
    let Some((t, space, member)) = repo::by_prefix(db, prefix)
        .await
        .context("look up feed token")?
    else {
        return Ok(None);
    };
    // Found by its public prefix; the secret part is compared in constant time.
    if !token::eq_ct(&t.token_digest, &token::digest(token)) || space.slug != slug {
        return Ok(None);
    }
    let now = Utc::now();
    if member.role.is_none() {
        return Ok(None);
    }
    if space.access_mode == AccessMode::Idp
        && let Some(why) = tokens::idp_refusal(Some(&member), Role::Viewer, now)
    {
        tracing::debug!(space = %space.slug, token = %t.id, why, "feed token refused (idp mode)");
        return Ok(None);
    }
    if t.last_used_at.is_none_or(|at| now - at >= TOUCH_EVERY) {
        repo::touch(db, t.id, now)
            .await
            .context("touch feed token")?;
    }
    Ok(Some(FeedAuth {
        token_id: t.id,
        space,
    }))
}

/// A token just created: the secret is shown only now.
pub struct Created {
    pub token: FeedTokenModel,
    pub member: UserModel,
    pub space: SpaceModel,
    pub secret: String,
}

/// `user_id` creates a feed token (a member as of now, under the space lock:
/// a concurrent removal cannot miss it).
pub async fn create(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
    name: &str,
) -> Result<Created, AppError> {
    let name = extract::text("name", name, NAME_MAX)?;
    let (prefix, secret) = token::new_feed_token()?;
    let txn = db.begin().await?;
    let (space, me) = members::lock_member(&txn, space_id, user_id).await?;
    if repo::count_of(&txn, space_id, user_id).await? >= PER_MEMBER_MAX {
        return Err(AppError::Unprocessable("too_many_feed_tokens"));
    }
    let new = NewFeedToken {
        space_id,
        user_id,
        name,
        prefix,
        token_digest: token::digest(&secret),
    };
    let t = repo::insert(&txn, new).await?;
    txn.commit().await?;
    Ok(Created {
        token: t,
        member: me,
        space,
        secret,
    })
}

/// Whose tokens `role` sees: an admin all of the space, anyone else only their own.
fn only_own(role: Role, user_id: Uuid) -> Option<Uuid> {
    (role < Role::Admin).then_some(user_id)
}

/// The feed tokens `user_id` (of `role`) may see, newest first, with their
/// members.
pub async fn list(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
    role: Role,
) -> Result<Vec<(FeedTokenModel, Option<UserModel>)>, AppError> {
    let rows = repo::list(db, space_id, only_own(role, user_id)).await?;
    let mut ids: Vec<Uuid> = rows.iter().map(|t| t.user_id).collect();
    ids.sort();
    ids.dedup();
    let members: HashMap<Uuid, UserModel> = users::by_ids(db, space_id, ids)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    Ok(rows
        .into_iter()
        .map(|t| {
            let member = members.get(&t.user_id).cloned();
            (t, member)
        })
        .collect())
}

/// Revokes token `id`: a member only their own (another's is 404, like an
/// unknown one), an admin any of the space.
pub async fn revoke(
    db: &DatabaseConnection,
    space_id: Uuid,
    user_id: Uuid,
    role: Role,
    id: Uuid,
) -> Result<(), AppError> {
    if repo::delete(db, space_id, id, only_own(role, user_id)).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admins_see_all_others_their_own() {
        let me = Uuid::new_v4();
        assert_eq!(only_own(Role::Viewer, me), Some(me));
        assert_eq!(only_own(Role::Editor, me), Some(me));
        assert_eq!(only_own(Role::Admin, me), None);
        assert_eq!(only_own(Role::Owner, me), None);
    }
}
