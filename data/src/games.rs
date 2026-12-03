//! Stored games.

mod list;

pub use list::{ListQuery, SortField, SortOrder, list};

use crate::models::GameRow;
use crate::{Error, Result};
use chrono::{DateTime, Utc};
use domain::{Game, GameId};
use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;
use std::num::NonZeroU32;

/// A game as [`upsert_batch`] sends it to `PostgreSQL`.
///
/// The field names must match the columns of the record in that query. sqlx can't
/// check that, and a missing field is saved as `NULL`, so a database test saves
/// and loads a game with every field set.
#[derive(serde::Serialize)]
struct UpsertRow<'a> {
    id: u32,
    kind: u32,
    slug: &'a str,
    name: &'a str,
    summary: Option<&'a str>,
    cover_image_id: Option<&'a str>,
    genre_ids: &'a [u32],
    platform_ids: &'a [u32],
    game_mode_ids: &'a [u32],
    theme_ids: &'a [u32],
    first_release_date: DateTime<Utc>,
    total_rating: Option<f64>,
    total_rating_count: Option<u32>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl<'a> From<&'a Game> for UpsertRow<'a> {
    fn from(game: &'a Game) -> Self {
        UpsertRow {
            id: game.id.0.get(),
            kind: game.kind.0,
            slug: &game.slug,
            name: &game.name,
            summary: game.summary.as_deref(),
            cover_image_id: game.cover_image_id.as_deref(),
            genre_ids: &game.genre_ids,
            platform_ids: &game.platform_ids,
            game_mode_ids: &game.game_mode_ids,
            theme_ids: &game.theme_ids,
            first_release_date: game.first_release_date,
            total_rating: game.total_rating,
            total_rating_count: game.total_rating_count,
            created_at: game.created_at,
            updated_at: game.updated_at,
        }
    }
}

/// Inserts or updates all of `games` with one statement, so either all or none of
/// them are saved. Each game may only occur once.
async fn upsert_batch(pool: &PgPool, games: &[Game]) -> Result<PgQueryResult> {
    let rows: Vec<UpsertRow> = games.iter().map(UpsertRow::from).collect();

    sqlx::query_file!(
        "queries/games/upsert_batch.sql",
        sqlx::types::Json(rows) as _
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

/// Inserts or updates one game.
pub async fn upsert(pool: &PgPool, game: &Game) -> Result<PgQueryResult> {
    upsert_batch(pool, std::slice::from_ref(game)).await
}

/// Saves `games` with one statement. If that fails, saves them one at a time, so
/// that one bad game doesn't keep the others from being saved.
///
/// Returns the games that couldn't be saved, with the reason.
pub async fn upsert_many(pool: &PgPool, games: &[Game]) -> Vec<(GameId, Error)> {
    if games.is_empty() || upsert_batch(pool, games).await.is_ok() {
        return Vec::new();
    }

    let mut failed = Vec::new();
    for game in games {
        if let Err(e) = upsert(pool, game).await {
            failed.push((game.id, e));
        }
    }
    failed
}

/// The game with this id, including games that [`list()`] hides.
pub async fn by_id(pool: &PgPool, id: u32) -> Result<Option<Game>> {
    let row = sqlx::query_file_as!(GameRow, "queries/games/get_by_id.sql", id as i32)
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(|r| Game::try_from(r).ok()))
}

/// The games with these ids, in no particular order.
pub(crate) async fn by_ids(pool: &PgPool, ids: &[i32]) -> Result<Vec<Game>> {
    let rows = sqlx::query_file_as!(GameRow, "queries/games/get_by_ids.sql", ids)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| Game::try_from(r).ok())
        .collect())
}

/// Removes a game.
pub async fn delete(pool: &PgPool, id: NonZeroU32) -> Result<PgQueryResult> {
    sqlx::query_file!("queries/games/delete.sql", id.get() as i32)
        .execute(pool)
        .await
        .map_err(Into::into)
}
