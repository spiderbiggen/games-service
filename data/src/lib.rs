use chrono::{DateTime, Utc};
use domain::{Game, GameId, GameType, GameTypeId};
use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;
use std::num::NonZeroU32;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Runs all pending migrations from the `data/migrations/` directory.
pub async fn run_migrations(pool: &PgPool) -> Result<()> {
    sqlx::migrate!().run(pool).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Internal row types (sqlx mapping)
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct GameTypeRow {
    id: i32,
    name: String,
}

#[derive(sqlx::FromRow)]
struct GameRow {
    id: i32,
    kind: i32,
    slug: String,
    name: String,
    first_release_date: DateTime<Utc>,
    total_rating: Option<f64>,
    total_rating_count: Option<i32>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<GameTypeRow> for GameType {
    fn from(row: GameTypeRow) -> Self {
        GameType {
            id: GameTypeId(u32::try_from(row.id).unwrap_or(0)),
            name: row.name,
        }
    }
}

impl TryFrom<GameRow> for Game {
    type Error = &'static str;

    fn try_from(row: GameRow) -> std::result::Result<Self, Self::Error> {
        let id_u32 = u32::try_from(row.id).map_err(|_| "game id is negative")?;
        let id = NonZeroU32::new(id_u32).ok_or("game id is zero")?;
        Ok(Game {
            id: GameId(id),
            kind: GameTypeId(u32::try_from(row.kind).unwrap_or(0)),
            slug: row.slug,
            name: row.name,
            first_release_date: row.first_release_date,
            total_rating: row.total_rating,
            total_rating_count: row
                .total_rating_count
                .map(|n| u32::try_from(n).unwrap_or(0)),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

// ---------------------------------------------------------------------------
// game_types
// ---------------------------------------------------------------------------

pub async fn upsert_game_type(pool: &PgPool, game_type: &GameType) -> Result<PgQueryResult> {
    sqlx::query!(
        "INSERT INTO game_types (id, name)
         VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
        i32::try_from(game_type.id.0).unwrap_or(i32::MAX),
        &game_type.name,
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// games
// ---------------------------------------------------------------------------

pub async fn upsert_game(pool: &PgPool, game: &Game) -> Result<PgQueryResult> {
    sqlx::query!(
        "INSERT INTO games
             (id, kind, slug, name, first_release_date, total_rating, total_rating_count,
              created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (id) DO UPDATE SET
             kind               = EXCLUDED.kind,
             slug               = EXCLUDED.slug,
             name               = EXCLUDED.name,
             first_release_date = EXCLUDED.first_release_date,
             total_rating       = EXCLUDED.total_rating,
             total_rating_count = EXCLUDED.total_rating_count,
             created_at         = EXCLUDED.created_at,
             updated_at         = EXCLUDED.updated_at",
        i32::try_from(game.id.0.get()).unwrap_or(i32::MAX),
        i32::try_from(game.kind.0).unwrap_or(i32::MAX),
        &game.slug,
        &game.name,
        game.first_release_date,
        game.total_rating,
        game.total_rating_count
            .map(|n| i32::try_from(n).unwrap_or(i32::MAX)),
        game.created_at,
        game.updated_at,
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// sync_state
// ---------------------------------------------------------------------------

/// Returns the timestamp of the last successful games sync, or `None` if no
/// sync has completed yet (i.e. the next sync should be a full sync).
pub async fn get_last_games_sync_at(pool: &PgPool) -> Result<Option<DateTime<Utc>>> {
    let row: Option<(Option<DateTime<Utc>>,)> =
        sqlx::query_as("SELECT last_games_sync_at FROM sync_state WHERE id = 1")
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(ts,)| ts))
}

/// Persists the timestamp of a completed games sync.
pub async fn set_last_games_sync_at(pool: &PgPool, at: DateTime<Utc>) -> Result<()> {
    sqlx::query("UPDATE sync_state SET last_games_sync_at = $1 WHERE id = 1")
        .bind(at)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_game(pool: &PgPool, id: u32) -> Result<PgQueryResult> {
    sqlx::query!(
        "DELETE FROM games WHERE id = $1",
        i32::try_from(id).unwrap_or(i32::MAX),
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

pub async fn get_game(pool: &PgPool, id: u32) -> Result<Option<Game>> {
    let row = sqlx::query_as!(
        GameRow,
        "SELECT id, kind, slug, name, first_release_date, total_rating, total_rating_count,
                created_at, updated_at
         FROM games
         WHERE id = $1",
        i32::try_from(id).unwrap_or(i32::MAX),
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| Game::try_from(r).ok()))
}

// ---------------------------------------------------------------------------
// list_games
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortField {
    #[default]
    FirstReleaseDate,
    TotalRating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Desc,
    Asc,
}

#[derive(Debug, Clone, Default)]
pub struct ListGamesQuery {
    pub limit: u32,
    pub offset: u32,
    pub kind: Option<u32>,
    pub name: Option<String>,
    pub sort_by: SortField,
    pub sort_order: SortOrder,
}

pub async fn list_games(pool: &PgPool, query: ListGamesQuery) -> Result<Vec<Game>> {
    let kind = query.kind.map(|k| i32::try_from(k).unwrap_or(i32::MAX));
    let name = query.name.map(|n| format!("%{n}%"));
    let limit = i64::from(query.limit);
    let offset = i64::from(query.offset);

    // ORDER BY cannot be parameterised, so we dispatch to one of four typed queries.
    // Optional filters use the `$n IS NULL OR col = $n` pattern so a single query
    // covers both the filtered and unfiltered cases without dynamic SQL.
    let rows: Vec<GameRow> = match (query.sort_by, query.sort_order) {
        (SortField::FirstReleaseDate, SortOrder::Asc) => {
            sqlx::query_as!(
                GameRow,
                "SELECT id, kind, slug, name, first_release_date, total_rating,
                    total_rating_count, created_at, updated_at
             FROM games
             WHERE ($1::INTEGER IS NULL OR kind = $1)
               AND ($2::TEXT IS NULL OR name ILIKE $2)
             ORDER BY first_release_date ASC
             LIMIT $3 OFFSET $4",
                kind,
                name,
                limit,
                offset,
            )
            .fetch_all(pool)
            .await?
        }
        (SortField::FirstReleaseDate, SortOrder::Desc) => {
            sqlx::query_as!(
                GameRow,
                "SELECT id, kind, slug, name, first_release_date, total_rating,
                    total_rating_count, created_at, updated_at
             FROM games
             WHERE ($1::INTEGER IS NULL OR kind = $1)
               AND ($2::TEXT IS NULL OR name ILIKE $2)
             ORDER BY first_release_date DESC
             LIMIT $3 OFFSET $4",
                kind,
                name,
                limit,
                offset,
            )
            .fetch_all(pool)
            .await?
        }
        (SortField::TotalRating, SortOrder::Asc) => {
            sqlx::query_as!(
                GameRow,
                "SELECT id, kind, slug, name, first_release_date, total_rating,
                    total_rating_count, created_at, updated_at
             FROM games
             WHERE ($1::INTEGER IS NULL OR kind = $1)
               AND ($2::TEXT IS NULL OR name ILIKE $2)
             ORDER BY total_rating ASC NULLS LAST
             LIMIT $3 OFFSET $4",
                kind,
                name,
                limit,
                offset,
            )
            .fetch_all(pool)
            .await?
        }
        (SortField::TotalRating, SortOrder::Desc) => {
            sqlx::query_as!(
                GameRow,
                "SELECT id, kind, slug, name, first_release_date, total_rating,
                    total_rating_count, created_at, updated_at
             FROM games
             WHERE ($1::INTEGER IS NULL OR kind = $1)
               AND ($2::TEXT IS NULL OR name ILIKE $2)
             ORDER BY total_rating DESC NULLS LAST
             LIMIT $3 OFFSET $4",
                kind,
                name,
                limit,
                offset,
            )
            .fetch_all(pool)
            .await?
        }
    };

    Ok(rows
        .into_iter()
        .filter_map(|r| Game::try_from(r).ok())
        .collect())
}
