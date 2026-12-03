//! Progress of the IGDB sync.

use crate::Result;
use chrono::{DateTime, Utc};
use sqlx::PgPool;

/// Returns the timestamp of the last successful games sync, or `None` if no
/// sync has completed yet (i.e. the next sync should be a full sync).
pub async fn last_games_sync_at(pool: &PgPool) -> Result<Option<DateTime<Utc>>> {
    let row = sqlx::query_file!("queries/sync_state/get_last_games_sync_at.sql")
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(|r| r.last_games_sync_at))
}

/// Persists the timestamp of a completed games sync.
pub async fn set_last_games_sync_at(pool: &PgPool, at: DateTime<Utc>) -> Result<()> {
    sqlx::query_file!("queries/sync_state/set_last_games_sync_at.sql", at)
        .execute(pool)
        .await?;
    Ok(())
}
