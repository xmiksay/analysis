//! Phase 13: skill versions, as the overview pages' (`page_versions`).
//!
//! - `skill_versions`: every write that changed a skill's name, description or
//!   body, with its author (user / API token, no foreign key: the history
//!   outlives them) and their label at that time; cascades from its skill.
//! - `skills.version_id`: the current version (deferred foreign key: a skill
//!   and its first version are written in one transaction, each pointing at the
//!   other).
//! - Every existing skill gets one version of its current text, authored by
//!   nobody (label `unknown`), at its `updated_at`.

use sea_orm_migration::prelude::*;

use super::ddl::{bytes_at_most, cascade, chars_between, index, matches, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270103_000001_skill_versions"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Skills {
    Table,
    SpaceId,
    Slug,
    Name,
    Description,
    Body,
    VersionId,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum SkillVersions {
    Table,
    Id,
    SpaceId,
    SkillSlug,
    Name,
    Description,
    Body,
    AuthorUserId,
    AuthorTokenId,
    AuthorLabel,
    CreatedAt,
}

const BODY_MAX: u32 = 204_800;
/// One line: no line break (as `skills.description`).
const ONE_LINE: &str = "^[^\\n\\r]*$";
/// The label of a version whose author is not known (the seeded ones).
const UNKNOWN_AUTHOR: &str = "unknown";

/// Raw SQL: the builder cannot make a foreign key DEFERRABLE.
const VERSION_FK: &str = "ALTER TABLE skills ADD CONSTRAINT skills_version_fk \
    FOREIGN KEY (space_id, version_id) REFERENCES skill_versions (space_id, id) \
    DEFERRABLE INITIALLY DEFERRED";

fn skill_versions() -> TableCreateStatement {
    use SkillVersions as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::SkillSlug))
        .col(text(T::Name).check(chars_between(T::Name, 1, 200)))
        .col(
            text(T::Description).check(
                chars_between(T::Description, 1, 300).and(matches(T::Description, ONE_LINE)),
            ),
        )
        .col(text(T::Body).check(bytes_at_most(T::Body, BODY_MAX)))
        .col(ColumnDef::new(T::AuthorUserId).uuid())
        .col(ColumnDef::new(T::AuthorTokenId).uuid())
        .col(text(T::AuthorLabel))
        .col(stamp(T::CreatedAt))
        .index(Index::create().unique().col(T::SpaceId).col(T::Id))
        .foreign_key(&mut cascade(
            ForeignKey::create()
                .from_col(T::SpaceId)
                .from_col(T::SkillSlug)
                .to_tbl(Skills::Table)
                .to_col(Skills::SpaceId)
                .to_col(Skills::Slug)
                .take(),
        ))
        .take()
}

/// One version per existing skill: its id first on the skill, then the row.
fn seed() -> Result<InsertStatement, DbErr> {
    use SkillVersions as V;
    let select = Query::select()
        .columns([
            Skills::VersionId,
            Skills::SpaceId,
            Skills::Slug,
            Skills::Name,
            Skills::Description,
            Skills::Body,
        ])
        .expr(Expr::val(UNKNOWN_AUTHOR))
        .column(Skills::UpdatedAt)
        .from(Skills::Table)
        .to_owned();
    Query::insert()
        .into_table(V::Table)
        .columns([
            V::Id,
            V::SpaceId,
            V::SkillSlug,
            V::Name,
            V::Description,
            V::Body,
            V::AuthorLabel,
            V::CreatedAt,
        ])
        .select_from(select)
        .map(|q| q.to_owned())
        .map_err(|e| DbErr::Custom(format!("seed skill versions: {e}")))
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(skill_versions()).await?;
        manager
            .create_index(
                index("skill_versions_skill", SkillVersions::Table)
                    .col(SkillVersions::SpaceId)
                    .col(SkillVersions::SkillSlug)
                    .col((SkillVersions::CreatedAt, IndexOrder::Desc))
                    .take(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Skills::Table)
                    .add_column(ColumnDef::new(Skills::VersionId).uuid())
                    .take(),
            )
            .await?;
        let ids = Query::update()
            .table(Skills::Table)
            .value(Skills::VersionId, Func::cust(Alias::new("gen_random_uuid")))
            .to_owned();
        manager.exec_stmt(ids).await?;
        manager.exec_stmt(seed()?).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Skills::Table)
                    .modify_column(ColumnDef::new(Skills::VersionId).uuid().not_null())
                    .take(),
            )
            .await?;
        manager
            .get_connection()
            .execute_unprepared(VERSION_FK)
            .await
            .map(drop)
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Dropping the column drops its foreign key.
        manager
            .alter_table(
                Table::alter()
                    .table(Skills::Table)
                    .drop_column(Skills::VersionId)
                    .take(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(SkillVersions::Table).take())
            .await
    }
}
