//! Spaces (each with its own OIDC provider, SMTP and access policy), their
//! users, sessions, pending OIDC logins, invitations, pending owner grants and
//! API tokens.
//!
//! Every space is autonomous: a user row belongs to exactly one space and
//! carries its role there (`NULL`: logged in, no access) and its last login
//! (`idp` mode: an API token lives only while its creator keeps logging in). Credentials of ours
//! are stored as SHA-256 digests only; the space's own secrets (OIDC client
//! secret, SMTP URL) AES-256-GCM encrypted (`crypto.rs`). `created_by` of
//! invitations and API tokens references `(space_id, user)`, so a row can never
//! point at a user of another space.

use sea_orm_migration::prelude::*;

use super::ddl::{chars_between, index, lowercase, matches, one_of, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261218_000001_auth_spaces"
    }
}

const ROLES: &[&str] = &["viewer", "editor", "admin", "owner"];

#[derive(DeriveIden, Clone, Copy)]
pub enum Spaces {
    Table,
    Id,
    Slug,
    Name,
    OidcIssuer,
    OidcClientId,
    OidcClientSecret,
    SmtpUrl,
    SmtpFrom,
    AccessMode,
    DefaultRole,
    AllowedEmailDomains,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Users {
    Table,
    Id,
    SpaceId,
    Issuer,
    Subject,
    Email,
    EmailVerified,
    Name,
    Role,
    CreatedAt,
    UpdatedAt,
    LastLoginAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Sessions {
    Table,
    Id,
    UserId,
    TokenDigest,
    CreatedAt,
    LastSeenAt,
    ExpiresAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum LoginStates {
    Table,
    State,
    SpaceId,
    Nonce,
    PkceVerifier,
    ReturnTo,
    ExpiresAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum OwnerGrants {
    Table,
    SpaceId,
    Email,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Invitations {
    Table,
    Id,
    SpaceId,
    Email,
    Role,
    TokenDigest,
    CreatedBy,
    CreatedAt,
    ExpiresAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum ApiTokens {
    Table,
    Id,
    SpaceId,
    Name,
    Role,
    Prefix,
    TokenDigest,
    CreatedBy,
    CreatedAt,
    LastUsedAt,
}

fn spaces() -> TableCreateStatement {
    use Spaces as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(
            text(T::Slug)
                .unique_key()
                .check(matches(T::Slug, "^[a-z0-9][a-z0-9-]{1,38}[a-z0-9]$")),
        )
        .col(text(T::Name).check(chars_between(T::Name, 1, 100)))
        .col(text(T::OidcIssuer))
        .col(text(T::OidcClientId))
        .col(ColumnDef::new(T::OidcClientSecret).binary().not_null())
        .col(ColumnDef::new(T::SmtpUrl).binary())
        .col(ColumnDef::new(T::SmtpFrom).text())
        .col(
            text(T::AccessMode)
                .default("invite_only")
                .check(one_of(T::AccessMode, &["invite_only", "open", "idp"])),
        )
        .col(
            text(T::DefaultRole)
                .default("viewer")
                .check(one_of(T::DefaultRole, &["viewer", "editor"])),
        )
        .col(
            ColumnDef::new(T::AllowedEmailDomains)
                .array(ColumnType::Text)
                .not_null()
                .default(Expr::cust("'{}'")),
        )
        .col(stamp(T::CreatedAt))
        .check(Expr::expr(Expr::col(T::SmtpUrl).is_null()).eq(Expr::col(T::SmtpFrom).is_null()))
        .take()
}

fn users() -> TableCreateStatement {
    use Users as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Issuer))
        .col(text(T::Subject))
        .col(ColumnDef::new(T::Email).text())
        .col(
            ColumnDef::new(T::EmailVerified)
                .boolean()
                .not_null()
                .default(false),
        )
        .col(ColumnDef::new(T::Name).text())
        .col(ColumnDef::new(T::Role).text().check(one_of(T::Role, ROLES)))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .col(ColumnDef::new(T::LastLoginAt).timestamp_with_time_zone())
        .foreign_key(&mut space_fk())
        .index(
            Index::create()
                .unique()
                .col(T::SpaceId)
                .col(T::Issuer)
                .col(T::Subject),
        )
        .index(Index::create().unique().col(T::SpaceId).col(T::Id))
        .take()
}

fn sessions() -> TableCreateStatement {
    use Sessions as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::UserId))
        .col(
            ColumnDef::new(T::TokenDigest)
                .binary()
                .not_null()
                .unique_key(),
        )
        .col(stamp(T::CreatedAt))
        .col(stamp(T::LastSeenAt))
        .col(
            ColumnDef::new(T::ExpiresAt)
                .timestamp_with_time_zone()
                .not_null(),
        )
        .foreign_key(
            ForeignKey::create()
                .from_col(T::UserId)
                .to(Users::Table, Users::Id)
                .on_delete(ForeignKeyAction::Cascade),
        )
        .take()
}

fn login_states() -> TableCreateStatement {
    use LoginStates as T;
    Table::create()
        .table(T::Table)
        .col(text(T::State).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Nonce))
        .col(text(T::PkceVerifier))
        .col(text(T::ReturnTo))
        .col(
            ColumnDef::new(T::ExpiresAt)
                .timestamp_with_time_zone()
                .not_null(),
        )
        .foreign_key(&mut space_fk())
        .take()
}

/// Valid 7 days from `created_at` (checked at login, purged hourly).
fn owner_grants() -> TableCreateStatement {
    use OwnerGrants as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(text(T::Email).check(lowercase(T::Email).and(chars_between(T::Email, 3, 254))))
        .col(stamp(T::CreatedAt))
        .primary_key(Index::create().col(T::SpaceId).col(T::Email))
        .foreign_key(&mut space_fk())
        .take()
}

fn invitations() -> TableCreateStatement {
    use Invitations as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Email).check(chars_between(T::Email, 3, 254)))
        .col(text(T::Role).check(one_of(T::Role, ROLES)))
        .col(
            ColumnDef::new(T::TokenDigest)
                .binary()
                .not_null()
                .unique_key(),
        )
        .col(ColumnDef::new(T::CreatedBy).uuid())
        .col(stamp(T::CreatedAt))
        .col(
            ColumnDef::new(T::ExpiresAt)
                .timestamp_with_time_zone()
                .not_null(),
        )
        .foreign_key(&mut space_fk())
        .take()
}

fn api_tokens() -> TableCreateStatement {
    use ApiTokens as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Name).check(chars_between(T::Name, 1, 100)))
        .col(text(T::Role).check(one_of(T::Role, &["viewer", "editor", "admin"])))
        .col(text(T::Prefix).unique_key())
        .col(
            ColumnDef::new(T::TokenDigest)
                .binary()
                .not_null()
                .unique_key(),
        )
        .col(ColumnDef::new(T::CreatedBy).uuid())
        .col(stamp(T::CreatedAt))
        .col(ColumnDef::new(T::LastUsedAt).timestamp_with_time_zone())
        .foreign_key(&mut space_fk())
        .take()
}

/// The creator of an invitation / token is a user of the same space. Raw SQL: the
/// builder has no column list for `ON DELETE SET NULL (col)` (a plain `SET NULL` would
/// also clear the NOT NULL `space_id`).
const CREATED_BY_FKS: &str = "
ALTER TABLE invitations ADD FOREIGN KEY (space_id, created_by) REFERENCES users (space_id, id)
    ON DELETE SET NULL (created_by);
ALTER TABLE api_tokens ADD FOREIGN KEY (space_id, created_by) REFERENCES users (space_id, id)
    ON DELETE SET NULL (created_by);
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            spaces(),
            users(),
            sessions(),
            login_states(),
            owner_grants(),
            invitations(),
            api_tokens(),
        ] {
            manager.create_table(table).await?;
        }
        manager
            .get_connection()
            .execute_unprepared(CREATED_BY_FKS)
            .await?;
        for index in [
            index("users_space_role", Users::Table)
                .col(Users::SpaceId)
                .col(Users::Role)
                .take(),
            index("sessions_user_id", Sessions::Table)
                .col(Sessions::UserId)
                .take(),
            index("sessions_expires_at", Sessions::Table)
                .col(Sessions::ExpiresAt)
                .take(),
            index("login_states_expires_at", LoginStates::Table)
                .col(LoginStates::ExpiresAt)
                .take(),
            index("invitations_space_created_by", Invitations::Table)
                .col(Invitations::SpaceId)
                .col(Invitations::CreatedBy)
                .take(),
            index("invitations_expires_at", Invitations::Table)
                .col(Invitations::ExpiresAt)
                .take(),
            index("api_tokens_space_created_by", ApiTokens::Table)
                .col(ApiTokens::SpaceId)
                .col(ApiTokens::CreatedBy)
                .take(),
        ] {
            manager.create_index(index).await?;
        }
        Ok(())
    }

    // Dropping a table drops its indexes and foreign keys.
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let tables: [DynIden; 7] = [
            ApiTokens::Table.into_iden(),
            Invitations::Table.into_iden(),
            OwnerGrants::Table.into_iden(),
            LoginStates::Table.into_iden(),
            Sessions::Table.into_iden(),
            Users::Table.into_iden(),
            Spaces::Table.into_iden(),
        ];
        for table in tables {
            manager
                .drop_table(Table::drop().table(table).take())
                .await?;
        }
        Ok(())
    }
}
