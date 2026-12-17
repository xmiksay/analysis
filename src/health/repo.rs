//! The readiness probe's database round trip.

use sea_orm::{DatabaseConnection, DbErr};

pub async fn ping(db: &DatabaseConnection) -> Result<(), DbErr> {
    db.ping().await
}
