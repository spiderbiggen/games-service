use chrono::{DateTime, Utc};
use domain::{Game, GameId, GameType, GameTypeId};
use sqlx::postgres::PgQueryResult;
use sqlx::{PgPool, QueryBuilder};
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
    let result = sqlx::query(
        "INSERT INTO game_types (id, name)
         VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
    )
    .bind(i32::try_from(game_type.id.0).unwrap_or(i32::MAX))
    .bind(&game_type.name)
    .execute(pool)
    .await?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// games
// ---------------------------------------------------------------------------

pub async fn upsert_game(pool: &PgPool, game: &Game) -> Result<PgQueryResult> {
    let result = sqlx::query(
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
    )
    .bind(i32::try_from(game.id.0.get()).unwrap_or(i32::MAX))
    .bind(i32::try_from(game.kind.0).unwrap_or(i32::MAX))
    .bind(&game.slug)
    .bind(&game.name)
    .bind(game.first_release_date)
    .bind(game.total_rating)
    .bind(
        game.total_rating_count
            .map(|n| i32::try_from(n).unwrap_or(i32::MAX)),
    )
    .bind(game.created_at)
    .bind(game.updated_at)
    .execute(pool)
    .await?;
    Ok(result)
}

pub async fn delete_game(pool: &PgPool, id: u32) -> Result<PgQueryResult> {
    let result = sqlx::query("DELETE FROM games WHERE id = $1")
        .bind(i32::try_from(id).unwrap_or(i32::MAX))
        .execute(pool)
        .await?;
    Ok(result)
}

pub async fn get_game(pool: &PgPool, id: u32) -> Result<Option<Game>> {
    let row = sqlx::query_as::<_, GameRow>("SELECT * FROM games WHERE id = $1")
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
    pub sort_by: SortField,
    pub sort_order: SortOrder,
}

pub async fn list_games(pool: &PgPool, query: ListGamesQuery) -> Result<Vec<Game>> {
    let mut qb: QueryBuilder<sqlx::Postgres> = QueryBuilder::new("SELECT * FROM games WHERE 1=1");

    if let Some(kind) = query.kind {
        qb.push(" AND kind = ")
            .push_bind(i32::try_from(kind).unwrap_or(i32::MAX));
    }
    if let Some(ref name) = query.name {
        qb.push(" AND name ILIKE ").push_bind(format!("%{name}%"));
    }

    match query.sort_by {
        SortField::FirstReleaseDate => match query.sort_order {
            SortOrder::Desc => qb.push(" ORDER BY first_release_date DESC"),
            SortOrder::Asc => qb.push(" ORDER BY first_release_date ASC"),
        },
        SortField::TotalRating => match query.sort_order {
            SortOrder::Desc => qb.push(" ORDER BY total_rating DESC NULLS LAST"),
            SortOrder::Asc => qb.push(" ORDER BY total_rating ASC NULLS LAST"),
        },
    };

    qb.push(" LIMIT ").push_bind(i64::from(query.limit));
    qb.push(" OFFSET ").push_bind(i64::from(query.offset));

    let rows = qb.build_query_as::<GameRow>().fetch_all(pool).await?;

    Ok(rows
        .into_iter()
        .filter_map(|r| Game::try_from(r).ok())
        .collect())
}
