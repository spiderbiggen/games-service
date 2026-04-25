use chrono::{DateTime, Utc};
use domain::{Game, GameId, GameType, GameTypeId, Genre, Platform};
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
    summary: Option<String>,
    cover_image_id: Option<String>,
    genre_ids: Vec<i32>,
    platform_ids: Vec<i32>,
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
            summary: row.summary,
            cover_image_id: row.cover_image_id,
            genre_ids: row
                .genre_ids
                .iter()
                .filter_map(|&n| u32::try_from(n).ok())
                .collect(),
            platform_ids: row
                .platform_ids
                .iter()
                .filter_map(|&n| u32::try_from(n).ok())
                .collect(),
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
    sqlx::query(
        "INSERT INTO game_types (id, name)
         VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
    )
    .bind(i32::try_from(game_type.id.0).unwrap_or(i32::MAX))
    .bind(&game_type.name)
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// genres
// ---------------------------------------------------------------------------

pub async fn upsert_genre(pool: &PgPool, genre: &Genre) -> Result<PgQueryResult> {
    sqlx::query(
        "INSERT INTO genres (id, name) VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
    )
    .bind(i32::try_from(genre.id.0).unwrap_or(i32::MAX))
    .bind(&genre.name)
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// platforms
// ---------------------------------------------------------------------------

pub async fn upsert_platform(pool: &PgPool, platform: &Platform) -> Result<PgQueryResult> {
    sqlx::query(
        "INSERT INTO platforms (id, name) VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
    )
    .bind(i32::try_from(platform.id.0).unwrap_or(i32::MAX))
    .bind(&platform.name)
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// games
// ---------------------------------------------------------------------------

pub async fn upsert_game(pool: &PgPool, game: &Game) -> Result<PgQueryResult> {
    let genre_ids: Vec<i32> = game
        .genre_ids
        .iter()
        .map(|&n| i32::try_from(n).unwrap_or(i32::MAX))
        .collect();
    let platform_ids: Vec<i32> = game
        .platform_ids
        .iter()
        .map(|&n| i32::try_from(n).unwrap_or(i32::MAX))
        .collect();

    sqlx::query(
        "INSERT INTO games
             (id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
              first_release_date, total_rating, total_rating_count,
              created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
         ON CONFLICT (id) DO UPDATE SET
             kind               = EXCLUDED.kind,
             slug               = EXCLUDED.slug,
             name               = EXCLUDED.name,
             summary            = EXCLUDED.summary,
             cover_image_id     = EXCLUDED.cover_image_id,
             genre_ids          = EXCLUDED.genre_ids,
             platform_ids       = EXCLUDED.platform_ids,
             first_release_date = EXCLUDED.first_release_date,
             total_rating       = EXCLUDED.total_rating,
             total_rating_count = EXCLUDED.total_rating_count,
             created_at         = EXCLUDED.created_at,
             updated_at         = EXCLUDED.updated_at",
    )
    .bind(i32::try_from(game.id.0.get()).unwrap_or(i32::MAX))
    .bind(i32::try_from(game.kind.0).unwrap_or(i32::MAX))
    .bind(&game.slug)
    .bind(&game.name)
    .bind(game.summary.as_deref())
    .bind(game.cover_image_id.as_deref())
    .bind(&genre_ids)
    .bind(&platform_ids)
    .bind(game.first_release_date)
    .bind(game.total_rating)
    .bind(
        game.total_rating_count
            .map(|n| i32::try_from(n).unwrap_or(i32::MAX)),
    )
    .bind(game.created_at)
    .bind(game.updated_at)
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
    sqlx::query("DELETE FROM games WHERE id = $1")
        .bind(i32::try_from(id).unwrap_or(i32::MAX))
        .execute(pool)
        .await
        .map_err(Into::into)
}

pub async fn get_game(pool: &PgPool, id: u32) -> Result<Option<Game>> {
    let row: Option<GameRow> = sqlx::query_as(
        "SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
                first_release_date, total_rating, total_rating_count,
                created_at, updated_at
         FROM games
         WHERE id = $1",
    )
    .bind(i32::try_from(id).unwrap_or(i32::MAX))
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
    pub genre_id: Option<u32>,
    pub platform_id: Option<u32>,
    pub sort_by: SortField,
    pub sort_order: SortOrder,
}

pub async fn list_games(pool: &PgPool, query: ListGamesQuery) -> Result<Vec<Game>> {
    let mut qb = sqlx::QueryBuilder::new(
        "SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
                first_release_date, total_rating, total_rating_count, created_at, updated_at
         FROM games WHERE true",
    );
    if let Some(k) = query.kind {
        qb.push(" AND kind = ")
            .push_bind(i32::try_from(k).unwrap_or(i32::MAX));
    }
    if let Some(name) = &query.name {
        qb.push(" AND name ILIKE ")
            .push_bind(format!("%{name}%"));
    }
    if let Some(g) = query.genre_id {
        qb.push(" AND ")
            .push_bind(i32::try_from(g).unwrap_or(i32::MAX))
            .push(" = ANY(genre_ids)");
    }
    if let Some(p) = query.platform_id {
        qb.push(" AND ")
            .push_bind(i32::try_from(p).unwrap_or(i32::MAX))
            .push(" = ANY(platform_ids)");
    }
    match (query.sort_by, query.sort_order) {
        (SortField::FirstReleaseDate, SortOrder::Asc) => {
            qb.push(" ORDER BY first_release_date ASC");
        }
        (SortField::FirstReleaseDate, SortOrder::Desc) => {
            qb.push(" ORDER BY first_release_date DESC");
        }
        (SortField::TotalRating, SortOrder::Asc) => {
            qb.push(" ORDER BY total_rating ASC NULLS LAST");
        }
        (SortField::TotalRating, SortOrder::Desc) => {
            qb.push(" ORDER BY total_rating DESC NULLS LAST");
        }
    }
    qb.push(" LIMIT ").push_bind(i64::from(query.limit));
    qb.push(" OFFSET ").push_bind(i64::from(query.offset));

    let rows: Vec<GameRow> = qb.build_query_as().fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| Game::try_from(r).ok())
        .collect())
}
