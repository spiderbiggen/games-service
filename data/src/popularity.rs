//! IGDB popularity values of games.

use crate::Result;
use domain::GamePopularity;
use sqlx::PgPool;

/// Returns how many games have a popularity value, including games that are not stored.
pub async fn count(pool: &PgPool) -> Result<u64> {
    let count = sqlx::query_file_scalar!("queries/popularity/count.sql")
        .fetch_one(pool)
        .await?;
    Ok(count as u64)
}

/// Replaces all popularity values in one transaction, so readers see either the
/// old or the new set, and a failure keeps the old one.
///
/// Each game may only occur once.
pub async fn replace_all(pool: &PgPool, popularity: &[GamePopularity]) -> Result<()> {
    let (game_ids, values): (Vec<i32>, Vec<f64>) = popularity
        .iter()
        .map(|p| (p.game_id.0.get() as i32, p.popularity))
        .unzip();

    let mut transaction = pool.begin().await?;
    sqlx::query_file!("queries/popularity/delete_all.sql")
        .execute(&mut *transaction)
        .await?;
    sqlx::query_file!("queries/popularity/insert.sql", &game_ids, &values)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(())
}
