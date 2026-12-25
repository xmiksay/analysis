//! The article of an ignored news item is never fetched.
//!
//! - `news.article_status` gains `skipped`: the article of an `ignored` item
//!   (`pending` again once the item is restored). The `pending` articles of
//!   items already ignored become `skipped` (lease cleared, attempts kept).
//! - `news_ignored_not_pending`: an ignored item's article is never `pending`
//!   (the article worker claims `pending` ones only).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270108_000001_article_skipped"
    }
}

#[derive(DeriveIden)]
enum News {
    Table,
    Status,
    ArticleStatus,
    ArticleLeaseUntil,
}

// Raw SQL: the builder can neither replace a column's check nor add a table
// check to an existing table.
const CHECK_UP: &str = "ALTER TABLE news DROP CONSTRAINT news_article_status_check, \
       ADD CONSTRAINT news_article_status_check \
       CHECK (article_status IN ('pending', 'ok', 'failed', 'none', 'skipped'))";
const PAIR_UP: &str = "ALTER TABLE news ADD CONSTRAINT news_ignored_not_pending \
       CHECK (status <> 'ignored' OR article_status <> 'pending')";
const PAIR_DOWN: &str = "ALTER TABLE news DROP CONSTRAINT news_ignored_not_pending";
const CHECK_DOWN: &str = "ALTER TABLE news DROP CONSTRAINT news_article_status_check, \
       ADD CONSTRAINT news_article_status_check \
       CHECK (article_status IN ('pending', 'ok', 'failed', 'none'))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(CHECK_UP).await?;
        manager
            .exec_stmt(
                Query::update()
                    .table(News::Table)
                    .value(News::ArticleStatus, "skipped")
                    .value(News::ArticleLeaseUntil, Keyword::Null)
                    .and_where(Expr::col(News::Status).eq("ignored"))
                    .and_where(Expr::col(News::ArticleStatus).eq("pending"))
                    .to_owned(),
            )
            .await?;
        db.execute_unprepared(PAIR_UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(PAIR_DOWN).await?;
        manager
            .exec_stmt(
                Query::update()
                    .table(News::Table)
                    .value(News::ArticleStatus, "pending")
                    .and_where(Expr::col(News::ArticleStatus).eq("skipped"))
                    .to_owned(),
            )
            .await?;
        db.execute_unprepared(CHECK_DOWN).await?;
        Ok(())
    }
}
