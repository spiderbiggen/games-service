use crate::Result;
use domain::Genre;
use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;

/// Inserts or updates a genre.
pub async fn upsert(pool: &PgPool, genre: &Genre) -> Result<PgQueryResult> {
    sqlx::query_file!("queries/genres/upsert.sql", genre.id.0 as i32, genre.name)
        .execute(pool)
        .await
        .map_err(Into::into)
}
