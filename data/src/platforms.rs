use crate::Result;
use domain::Platform;
use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;

/// Inserts or updates a platform.
pub async fn upsert(pool: &PgPool, platform: &Platform) -> Result<PgQueryResult> {
    sqlx::query_file!(
        "queries/platforms/upsert.sql",
        platform.id.0 as i32,
        platform.name
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}
