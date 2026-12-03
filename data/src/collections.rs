//! Collections (series) of games.

use crate::{EROTIC_THEME_ID, Result};
use domain::{Collection, CollectionId, CollectionSummary};
use sqlx::PgPool;

/// Returns how many collections are stored.
pub async fn count(pool: &PgPool) -> Result<u64> {
    let count = sqlx::query_file_scalar!("queries/collections/count.sql")
        .fetch_one(pool)
        .await?;
    Ok(count as u64)
}

/// The collection with this id, or `None` if it doesn't exist or none of its games
/// is listed by [`games::list`](crate::games::list).
pub async fn by_id(pool: &PgPool, id: u32) -> Result<Option<CollectionSummary>> {
    let row = sqlx::query_file!(
        "queries/collections/get_by_id.sql",
        id as i32,
        EROTIC_THEME_ID
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| CollectionSummary {
        id: CollectionId(row.id as u32),
        name: row.name,
        slug: row.slug,
        game_count: u32::try_from(row.game_count).unwrap_or(u32::MAX),
    }))
}

/// Replaces all collections and their games in one transaction, so readers see
/// either the old or the new set, and a failure keeps the old one.
///
/// Each collection may only occur once, and so may each game in a collection.
pub async fn replace_all(pool: &PgPool, collections: &[Collection]) -> Result<()> {
    let ids: Vec<i32> = collections.iter().map(|c| c.id.0 as i32).collect();
    let names: Vec<&str> = collections.iter().map(|c| c.name.as_str()).collect();
    let slugs: Vec<&str> = collections.iter().map(|c| c.slug.as_str()).collect();
    let (member_collection_ids, member_game_ids): (Vec<i32>, Vec<i32>) = collections
        .iter()
        .flat_map(|c| {
            c.game_ids
                .iter()
                .map(|game_id| (c.id.0 as i32, game_id.0.get() as i32))
        })
        .unzip();

    let mut transaction = pool.begin().await?;
    sqlx::query_file!("queries/collections/delete_all.sql")
        .execute(&mut *transaction)
        .await?;
    sqlx::query_file!(
        "queries/collections/insert.sql",
        &ids,
        &names as &[&str],
        &slugs as &[&str]
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query_file!(
        "queries/collections/insert_games.sql",
        &member_collection_ids,
        &member_game_ids
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}
