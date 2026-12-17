//! `analysis space …` — the instance admin's commands. Creating a space is
//! not possible over HTTP. Each function returns the text to print.

use anyhow::{Context, Result, bail};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use uuid::Uuid;

use crate::entity::{member, space};
use crate::extract;
use crate::host::Hosts;
use crate::mail::{self, Mailer};
use crate::space::role::Role;
use crate::space::{NAME_MAX, invitations, slug};

/// Creates the space and an owner invitation for `owner_email`; the link is
/// printed and, with SMTP, e-mailed (a mail failure does not undo the space).
pub async fn create(
    db: &DatabaseConnection,
    hosts: &Hosts,
    mailer: Option<&dyn Mailer>,
    slug: &str,
    name: &str,
    owner_email: &str,
) -> Result<String> {
    if let Err(reason) = slug::validate(slug) {
        bail!("invalid slug {slug:?}: {reason} (3–40 chars of a-z, 0-9, '-', not at either end)");
    }
    let name = extract::text("name", name, NAME_MAX)
        .map_err(|_| anyhow::anyhow!("--name must be 1–{NAME_MAX} characters"))?;
    let email = extract::email(owner_email)
        .map_err(|_| anyhow::anyhow!("--owner-email is not an e-mail address"))?;
    if find(db, slug).await?.is_some() {
        bail!("space {slug:?} already exists");
    }

    let txn = db.begin().await.context("begin")?;
    let s = space::ActiveModel {
        id: Set(Uuid::new_v4()),
        slug: Set(slug.to_string()),
        name: Set(name),
        created_at: Set(Utc::now()),
    }
    .insert(&txn)
    .await
    .context("insert space")?;
    let (inv, token) = invitations::insert(&txn, s.id, email, Role::Owner, None).await?;
    txn.commit().await.context("commit")?;

    let url = invitations::accept_url(hosts, &token);
    let mut out = format!(
        "created space {} ({})\nowner invitation for {} (valid 7 days):\n  {url}\n",
        s.slug,
        hosts.space_url(&s.slug),
        inv.email
    );
    match mailer {
        None => out.push_str("SMTP not configured: send the link yourself\n"),
        Some(m) => match m
            .send(mail::invitation(&inv.email, &s.name, Role::Owner, &url))
            .await
        {
            Ok(()) => out.push_str(&format!("e-mailed to {}\n", inv.email)),
            Err(e) => out.push_str(&format!("e-mail failed ({e:#}): send the link yourself\n")),
        },
    }
    Ok(out)
}

/// One line per space: slug, member count, name.
pub async fn list(db: &DatabaseConnection) -> Result<String> {
    let spaces = space::Entity::find()
        .order_by_asc(space::Column::Slug)
        .all(db)
        .await
        .context("list spaces")?;
    let mut out = String::new();
    for s in spaces {
        let members = member::Entity::find()
            .filter(member::Column::SpaceId.eq(s.id))
            .count(db)
            .await
            .context("count members")?;
        out.push_str(&format!("{}\t{members} members\t{}\n", s.slug, s.name));
    }
    if out.is_empty() {
        out.push_str("no spaces\n");
    }
    Ok(out)
}

/// Deletes the space and everything in it; refuses without `yes`.
pub async fn delete(db: &DatabaseConnection, slug: &str, yes: bool) -> Result<String> {
    let Some(s) = find(db, slug).await? else {
        bail!("no space {slug:?}");
    };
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
