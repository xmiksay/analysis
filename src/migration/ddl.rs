//! Column and `CHECK` builders shared by the migrations.
//!
//! Frozen together with the migrations that call them: changing a helper changes
//! the schema those migrations create. A new rule gets a new helper.

use sea_orm_migration::prelude::extension::postgres::PgBinOper;
use sea_orm_migration::prelude::*;

use super::m20261218_000001_auth_spaces::Spaces;

/// `DEFAULT now()` (not `CURRENT_TIMESTAMP`: same value, but kept as the catalog had it).
pub fn now() -> SimpleExpr {
    Func::cust(Alias::new("now")).into()
}

/// `timestamptz NOT NULL DEFAULT now()`.
pub fn stamp<C: IntoIden>(col: C) -> ColumnDef {
    ColumnDef::new(col)
        .timestamp_with_time_zone()
        .not_null()
        .default(now())
        .take()
}

/// `uuid NOT NULL`.
pub fn uuid<C: IntoIden>(col: C) -> ColumnDef {
    ColumnDef::new(col).uuid().not_null().take()
}

/// `text NOT NULL`.
pub fn text<C: IntoIden>(col: C) -> ColumnDef {
    ColumnDef::new(col).text().not_null().take()
}

/// `text[] NOT NULL DEFAULT '{}'` with at most `max` elements.
pub fn text_array<C: IntoIden + Copy + 'static>(col: C, max: u32) -> ColumnDef {
    ColumnDef::new(col)
        .array(ColumnType::Text)
        .not_null()
        .default(Expr::cust("'{}'"))
        .check(cardinality_at_most(col, max))
        .take()
}

/// `col IN (…)`: an enumeration stored as `text`.
pub fn one_of<C: IntoIden + 'static>(col: C, values: &[&'static str]) -> SimpleExpr {
    Expr::col(col).is_in(values.iter().copied())
}

/// `char_length(col) BETWEEN lo AND hi`.
pub fn chars_between<C: IntoIden + 'static>(col: C, lo: u32, hi: u32) -> SimpleExpr {
    Expr::expr(Func::char_length(Expr::col(col))).between(lo, hi)
}

/// `octet_length(col) <= max`.
pub fn bytes_at_most<C: IntoIden + 'static>(col: C, max: u32) -> SimpleExpr {
    call("octet_length", col).lte(max)
}

/// `cardinality(col) <= max`.
pub fn cardinality_at_most<C: IntoIden + 'static>(col: C, max: u32) -> SimpleExpr {
    call("cardinality", col).lte(max)
}

/// `col ~ pattern`.
pub fn matches<C: IntoIden + 'static>(col: C, pattern: &str) -> SimpleExpr {
    Expr::col(col).binary(PgBinOper::Regex, pattern)
}

/// `col = lower(col)`.
pub fn lowercase<C: IntoIden + Copy + 'static>(col: C) -> SimpleExpr {
    Expr::col(col).eq(Func::lower(Expr::col(col)))
}

fn call<C: IntoIden + 'static>(func: &'static str, col: C) -> Expr {
    Expr::expr(Func::cust(Alias::new(func)).arg(Expr::col(col)))
}

/// `FOREIGN KEY (space_id) REFERENCES spaces (id) ON DELETE CASCADE`.
pub fn space_fk() -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_col(Alias::new("space_id"))
        .to_tbl(Spaces::Table)
        .to_col(Spaces::Id)
        .on_delete(ForeignKeyAction::Cascade)
        .take()
}

/// `FOREIGN KEY (space_id, col) REFERENCES table (space_id, id)`: a link that cannot cross spaces
/// (every domain table names these two columns alike).
pub fn scoped_fk<C: IntoIden, T: IntoIden + 'static>(
    col: C,
    table: T,
) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_col(Alias::new("space_id"))
        .from_col(col)
        .to_tbl(table)
        .to_col(Alias::new("space_id"))
        .to_col(Alias::new("id"))
        .take()
}

/// `fk … ON DELETE CASCADE`.
pub fn cascade(mut fk: ForeignKeyCreateStatement) -> ForeignKeyCreateStatement {
    fk.on_delete(ForeignKeyAction::Cascade).take()
}

/// A named index on `table`; the caller adds the columns.
pub fn index<T: IntoIden + 'static>(name: &str, table: T) -> IndexCreateStatement {
    Index::create().name(name).table(table).take()
}
