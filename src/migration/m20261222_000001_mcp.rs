//! Phase 5 (MCP): per-space skills and the MCP switches.
//!
//! - `spaces.mcp_remove_tools` (default `false`): whether the MCP server lists
//!   and allows its `remove_*` tools in the space (REST deletes do not depend
//!   on it).
//! - `spaces.mcp_output_schemas` (default `false`): whether `tools/list`
//!   carries each tool's `outputSchema` (about half of the list's size).
//! - `skills`: procedures the agent loads, keyed `(space_id, slug)` (the topic
//!   slug shape), `name` (1–200), `description` (one line, 1–300), `body`
//!   (markdown, ≤ 200 KiB), timestamps. No versions. ≤ 200 per space (an app
//!   rule).

use sea_orm_migration::prelude::*;

use super::ddl::{bytes_at_most, chars_between, matches, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261222_000001_mcp"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Spaces {
    Table,
    McpRemoveTools,
    McpOutputSchemas,
}

#[derive(DeriveIden, Clone, Copy)]
enum Skills {
    Table,
    SpaceId,
    Slug,
    Name,
    Description,
    Body,
    CreatedAt,
    UpdatedAt,
}

/// The topic / analysis slug shape: `[a-z0-9-]`, 1–80, no edge hyphen.
const SLUG: &str = "^[a-z0-9]([a-z0-9-]{0,78}[a-z0-9])?$";
/// One line: no line break.
const ONE_LINE: &str = "^[^\\n\\r]*$";
const BODY_MAX: u32 = 204_800;

fn skills() -> TableCreateStatement {
    use Skills as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(text(T::Slug).check(matches(T::Slug, SLUG)))
        .col(text(T::Name).check(chars_between(T::Name, 1, 200)))
        .col(
            text(T::Description).check(
                chars_between(T::Description, 1, 300).and(matches(T::Description, ONE_LINE)),
            ),
        )
        .col(text(T::Body).check(bytes_at_most(T::Body, BODY_MAX)))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .primary_key(Index::create().col(T::SpaceId).col(T::Slug))
        .foreign_key(&mut space_fk())
        .take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Spaces::Table)
                    .add_column(
                        ColumnDef::new(Spaces::McpRemoveTools)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .add_column(
                        ColumnDef::new(Spaces::McpOutputSchemas)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .take(),
            )
            .await?;
        manager.create_table(skills()).await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Skills::Table).take())
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Spaces::Table)
                    .drop_column(Spaces::McpRemoveTools)
                    .drop_column(Spaces::McpOutputSchemas)
                    .take(),
            )
            .await
    }
}
