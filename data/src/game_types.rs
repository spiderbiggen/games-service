use crate::Result;
use domain::GameType;
use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;

/// Inserts or updates a game type.
pub async fn upsert(pool: &PgPool, game_type: &GameType) -> Result<PgQueryResult> {
    sqlx::query_file!(
        "queries/game_types/upsert.sql",
        game_type.id.0 as i32,
        game_type.name
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}
