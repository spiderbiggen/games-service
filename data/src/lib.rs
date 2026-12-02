#![allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]

use chrono::{DateTime, Utc};
use domain::{
    Collection, CollectionId, CollectionSummary, Game, GameId, GamePopularity, GameType,
    GameTypeId, Genre, Platform, SearchResult,
};
pub use sqlx::PgPool;
use sqlx::postgres::PgQueryResult;
pub use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Postgres, QueryBuilder};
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
    game_mode_ids: Vec<i32>,
    theme_ids: Vec<i32>,
    first_release_date: DateTime<Utc>,
    total_rating: Option<f64>,
    total_rating_count: Option<i32>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<GameTypeRow> for GameType {
    fn from(row: GameTypeRow) -> Self {
        GameType {
            id: GameTypeId(row.id as u32),
            name: row.name,
        }
    }
}

impl TryFrom<GameRow> for Game {
    type Error = &'static str;

    fn try_from(row: GameRow) -> std::result::Result<Self, Self::Error> {
        let id = NonZeroU32::new(row.id as u32).ok_or("game id is zero")?;
        Ok(Game {
            id: GameId(id),
            kind: GameTypeId(row.kind as u32),
            slug: row.slug,
            name: row.name,
            summary: row.summary,
            cover_image_id: row.cover_image_id,
            genre_ids: row.genre_ids.iter().map(|&n| n as u32).collect(),
            platform_ids: row.platform_ids.iter().map(|&n| n as u32).collect(),
            game_mode_ids: row.game_mode_ids.iter().map(|&n| n as u32).collect(),
            theme_ids: row.theme_ids.iter().map(|&n| n as u32).collect(),
            first_release_date: row.first_release_date,
            total_rating: row.total_rating,
            total_rating_count: row.total_rating_count.map(|n| n as u32),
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
        game_type.id.0 as i32,
        game_type.name
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// genres
// ---------------------------------------------------------------------------

pub async fn upsert_genre(pool: &PgPool, genre: &Genre) -> Result<PgQueryResult> {
    sqlx::query!(
        "INSERT INTO genres (id, name) VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
        genre.id.0 as i32,
        genre.name
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// platforms
// ---------------------------------------------------------------------------

pub async fn upsert_platform(pool: &PgPool, platform: &Platform) -> Result<PgQueryResult> {
    sqlx::query!(
        "INSERT INTO platforms (id, name) VALUES ($1, $2)
         ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name",
        platform.id.0 as i32,
        platform.name
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

// ---------------------------------------------------------------------------
// games
// ---------------------------------------------------------------------------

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

    // The games travel as JSON because their id lists differ in length, which the
    // arrays that UNNEST takes can't hold.
    sqlx::query!(
        "INSERT INTO games
             (id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
              game_mode_ids, theme_ids, first_release_date, total_rating,
              total_rating_count, created_at, updated_at)
         SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
                game_mode_ids, theme_ids, first_release_date, total_rating,
                total_rating_count, created_at, updated_at
         FROM jsonb_to_recordset($1) AS game(
             id INTEGER, kind INTEGER, slug TEXT, name TEXT, summary TEXT,
             cover_image_id TEXT, genre_ids INTEGER[], platform_ids INTEGER[],
             game_mode_ids INTEGER[], theme_ids INTEGER[], first_release_date TIMESTAMPTZ,
             total_rating DOUBLE PRECISION, total_rating_count INTEGER,
             created_at TIMESTAMPTZ, updated_at TIMESTAMPTZ)
         ON CONFLICT (id) DO UPDATE SET
             kind               = EXCLUDED.kind,
             slug               = EXCLUDED.slug,
             name               = EXCLUDED.name,
             summary            = EXCLUDED.summary,
             cover_image_id     = EXCLUDED.cover_image_id,
             genre_ids          = EXCLUDED.genre_ids,
             platform_ids       = EXCLUDED.platform_ids,
             game_mode_ids      = EXCLUDED.game_mode_ids,
             theme_ids          = EXCLUDED.theme_ids,
             first_release_date = EXCLUDED.first_release_date,
             total_rating       = EXCLUDED.total_rating,
             total_rating_count = EXCLUDED.total_rating_count,
             created_at         = EXCLUDED.created_at,
             updated_at         = EXCLUDED.updated_at",
        sqlx::types::Json(rows) as _
    )
    .execute(pool)
    .await
    .map_err(Into::into)
}

pub async fn upsert_game(pool: &PgPool, game: &Game) -> Result<PgQueryResult> {
    upsert_batch(pool, std::slice::from_ref(game)).await
}

/// Saves `games` with one statement. If that fails, saves them one at a time, so
/// that one bad game doesn't keep the others from being saved.
///
/// Returns the games that couldn't be saved, with the reason.
pub async fn upsert_games(pool: &PgPool, games: &[Game]) -> Vec<(GameId, Error)> {
    if games.is_empty() || upsert_batch(pool, games).await.is_ok() {
        return Vec::new();
    }

    let mut failed = Vec::new();
    for game in games {
        if let Err(e) = upsert_game(pool, game).await {
            failed.push((game.id, e));
        }
    }
    failed
}

// ---------------------------------------------------------------------------
// game_popularity
// ---------------------------------------------------------------------------

/// Returns how many games have a popularity value, including games that are not stored.
pub async fn count_popularity(pool: &PgPool) -> Result<u64> {
    let count = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM game_popularity"#)
        .fetch_one(pool)
        .await?;
    Ok(count as u64)
}

/// Replaces all popularity values in one transaction, so readers see either the
/// old or the new set, and a failure keeps the old one.
///
/// Each game may only occur once.
pub async fn replace_popularity(pool: &PgPool, popularity: &[GamePopularity]) -> Result<()> {
    let (game_ids, values): (Vec<i32>, Vec<f64>) = popularity
        .iter()
        .map(|p| (p.game_id.0.get() as i32, p.popularity))
        .unzip();

    let mut transaction = pool.begin().await?;
    sqlx::query!("DELETE FROM game_popularity")
        .execute(&mut *transaction)
        .await?;
    sqlx::query!(
        "INSERT INTO game_popularity (game_id, popularity)
         SELECT * FROM UNNEST($1::INTEGER[], $2::DOUBLE PRECISION[])",
        &game_ids,
        &values
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// collections
// ---------------------------------------------------------------------------

/// Returns how many collections are stored.
pub async fn count_collections(pool: &PgPool) -> Result<u64> {
    let count = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM collections"#)
        .fetch_one(pool)
        .await?;
    Ok(count as u64)
}

/// Replaces all collections and their games in one transaction, so readers see
/// either the old or the new set, and a failure keeps the old one.
///
/// Each collection may only occur once, and so may each game in a collection.
pub async fn replace_collections(pool: &PgPool, collections: &[Collection]) -> Result<()> {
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
    sqlx::query!("DELETE FROM collections")
        .execute(&mut *transaction)
        .await?;
    sqlx::query!(
        "INSERT INTO collections (id, name, slug)
         SELECT * FROM UNNEST($1::INTEGER[], $2::TEXT[], $3::TEXT[])",
        &ids,
        &names as &[&str],
        &slugs as &[&str]
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query!(
        "INSERT INTO collection_games (collection_id, game_id)
         SELECT * FROM UNNEST($1::INTEGER[], $2::INTEGER[])",
        &member_collection_ids,
        &member_game_ids
    )
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Ranks the games and the collections whose name contains `name`, so that one
/// request can serve a search box. A collection scores the summed popularity of its
/// stored games that [`list_games`] lists, so a series ranks above its games.
///
/// The order is the one of [`SortField::Popularity`] with a name: exact matches
/// first, then entries with a score, then prefix matches, then the rest. Entries
/// with the same rank go by game rating count and then id, collections before
/// games.
///
/// Collections without a listed game are left out. Like [`list_games`], the
/// statement isn't cached, so `PostgreSQL` plans it for the actual name.
pub async fn search(pool: &PgPool, name: &str, limit: u32) -> Result<Vec<SearchResult>> {
    /// A ranked hit. `game_count` is only set for collections.
    #[derive(sqlx::FromRow)]
    struct Hit {
        kind: String,
        id: i32,
        collection_name: Option<String>,
        collection_slug: Option<String>,
        game_count: Option<i64>,
    }

    // The tiers are those of the popularity sort of `list_games_query`. The values are
    // bound as $1 (the escaped pattern), $2 (the name as typed), $3 (the erotic theme)
    // and $4 (the limit).
    let hits: Vec<Hit> = sqlx::query_as(
        r"
        SELECT kind, id, collection_name, collection_slug, game_count FROM (
            SELECT 'game' AS kind, g.id, NULL::TEXT AS collection_name,
                   NULL::TEXT AS collection_slug, NULL::BIGINT AS game_count,
                   CASE WHEN lower(immutable_unaccent(g.name)) = lower(immutable_unaccent($2)) THEN 0
                        WHEN p.popularity IS NOT NULL THEN 1
                        WHEN starts_with(lower(immutable_unaccent(g.name)),
                                         lower(immutable_unaccent($2))) THEN 2
                        ELSE 3 END AS tier,
                   p.popularity AS score, g.total_rating_count AS rating_count
            FROM games g
            LEFT JOIN game_popularity p ON p.game_id = g.id
            WHERE NOT ($3 = ANY(g.theme_ids))
              AND immutable_unaccent(g.name) ILIKE immutable_unaccent($1) ESCAPE '\'
            UNION ALL
            SELECT 'collection', c.id, c.name, c.slug, s.game_count,
                   CASE WHEN lower(immutable_unaccent(c.name)) = lower(immutable_unaccent($2)) THEN 0
                        WHEN s.score IS NOT NULL THEN 1
                        WHEN starts_with(lower(immutable_unaccent(c.name)),
                                         lower(immutable_unaccent($2))) THEN 2
                        ELSE 3 END,
                   s.score, NULL
            FROM collections c
            CROSS JOIN LATERAL (
                SELECT COUNT(*) AS game_count, SUM(p.popularity) AS score
                FROM collection_games cg
                JOIN games cgg ON cgg.id = cg.game_id AND NOT ($3 = ANY(cgg.theme_ids))
                LEFT JOIN game_popularity p ON p.game_id = cg.game_id
                WHERE cg.collection_id = c.id
            ) s
            WHERE s.game_count > 0
              AND immutable_unaccent(c.name) ILIKE immutable_unaccent($1) ESCAPE '\'
        ) hit
        ORDER BY tier, score DESC NULLS LAST, rating_count DESC NULLS LAST, kind, id
        LIMIT $4",
    )
    .bind(format!("%{}%", escape_like(name)))
    .bind(name)
    .bind(EROTIC_THEME_ID)
    .bind(i64::from(limit))
    .persistent(false)
    .fetch_all(pool)
    .await?;

    let game_ids: Vec<i32> = hits
        .iter()
        .filter(|hit| hit.kind == "game")
        .map(|hit| hit.id)
        .collect();
    let mut games: std::collections::HashMap<i32, Game> = sqlx::query_as!(
        GameRow,
        "SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
                game_mode_ids, theme_ids, first_release_date, total_rating, total_rating_count,
                created_at, updated_at
         FROM games
         WHERE id = ANY($1)",
        &game_ids
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .filter_map(|row| {
        let id = row.id;
        Game::try_from(row).ok().map(|game| (id, game))
    })
    .collect();

    // A game deleted between the two statements is simply missing.
    Ok(hits
        .into_iter()
        .filter_map(|hit| match hit.kind.as_str() {
            "game" => games
                .remove(&hit.id)
                .map(|game| SearchResult::Game(Box::new(game))),
            _ => Some(SearchResult::Collection(CollectionSummary {
                id: CollectionId(hit.id as u32),
                name: hit.collection_name?,
                slug: hit.collection_slug?,
                game_count: hit
                    .game_count
                    .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX)),
            })),
        })
        .collect())
}

// ---------------------------------------------------------------------------
// sync_state
// ---------------------------------------------------------------------------

/// Returns the timestamp of the last successful games sync, or `None` if no
/// sync has completed yet (i.e. the next sync should be a full sync).
pub async fn get_last_games_sync_at(pool: &PgPool) -> Result<Option<DateTime<Utc>>> {
    let row = sqlx::query!("SELECT last_games_sync_at FROM sync_state WHERE id = 1")
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(|r| r.last_games_sync_at))
}

/// Persists the timestamp of a completed games sync.
pub async fn set_last_games_sync_at(pool: &PgPool, at: DateTime<Utc>) -> Result<()> {
    sqlx::query!(
        "UPDATE sync_state SET last_games_sync_at = $1 WHERE id = 1",
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_game(pool: &PgPool, id: NonZeroU32) -> Result<PgQueryResult> {
    sqlx::query!("DELETE FROM games WHERE id = $1", id.get() as i32)
        .execute(pool)
        .await
        .map_err(Into::into)
}

pub async fn get_game(pool: &PgPool, id: u32) -> Result<Option<Game>> {
    let row = sqlx::query_as!(
        GameRow,
        "SELECT id, kind, slug, name, summary, cover_image_id, genre_ids, platform_ids,
                game_mode_ids, theme_ids, first_release_date, total_rating, total_rating_count,
                created_at, updated_at
         FROM games
         WHERE id = $1",
        id as i32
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
    /// Most popular first, games without popularity data last. With a name filter,
    /// exact matches come first, then games with popularity data, then other prefix
    /// matches, then the rest.
    Popularity,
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
    /// Case- and accent-insensitive substring of the name, matched literally.
    pub name: Option<String>,
    /// `Some(true)` keeps only multiplayer games. `Some(false)` keeps the rest,
    /// including games without game modes.
    pub multiplayer: Option<bool>,
    pub genre_id: Option<u32>,
    pub platform_id: Option<u32>,
    pub sort_by: SortField,
    pub sort_order: SortOrder,
}

/// IGDB's "Erotic" theme.
const EROTIC_THEME_ID: i32 = 42;

/// IGDB's Multiplayer, Co-operative, Massively Multiplayer Online and Battle
/// Royale game modes.
const MULTIPLAYER_GAME_MODE_IDS: [i32; 4] = [2, 3, 5, 6];

/// Escapes the characters that have a special meaning in a `LIKE` pattern.
fn escape_like(value: &str) -> String {
    value
        .replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_")
}

/// Lists the games matching the filters. Games with the erotic theme are never listed.
///
/// The statement isn't cached, so `PostgreSQL` plans it for the actual values. A
/// cached statement may get a generic plan, which uses the name search index even
/// for names too short to benefit and is then many times slower.
pub async fn list_games(pool: &PgPool, query: ListGamesQuery) -> Result<Vec<Game>> {
    let rows: Vec<GameRow> = list_games_query(&query)
        .build_query_as()
        .persistent(false)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .filter_map(|r| Game::try_from(r).ok())
        .collect())
}

/// Builds the query behind [`list_games`], with only the filters in use.
///
/// It isn't checked at compile time, so the database tests run every sort and
/// filter. Only fixed text may be pushed as SQL: bind every value.
fn list_games_query(query: &ListGamesQuery) -> QueryBuilder<Postgres> {
    let mut sql = QueryBuilder::new(
        "SELECT g.id, g.kind, g.slug, g.name, g.summary, g.cover_image_id, g.genre_ids, \
         g.platform_ids, g.game_mode_ids, g.theme_ids, g.first_release_date, g.total_rating, \
         g.total_rating_count, g.created_at, g.updated_at \
         FROM games g",
    );
    if query.sort_by == SortField::Popularity {
        sql.push(" LEFT JOIN game_popularity p ON p.game_id = g.id");
    }

    sql.push(" WHERE NOT (")
        .push_bind(EROTIC_THEME_ID)
        .push(" = ANY(g.theme_ids))");
    if let Some(kind) = query.kind {
        sql.push(" AND g.kind = ").push_bind(kind as i32);
    }
    if let Some(name) = &query.name {
        sql.push(" AND immutable_unaccent(g.name) ILIKE immutable_unaccent(")
            .push_bind(format!("%{}%", escape_like(name)))
            .push(r") ESCAPE '\'");
    }
    if let Some(genre_id) = query.genre_id {
        sql.push(" AND ")
            .push_bind(genre_id as i32)
            .push(" = ANY(g.genre_ids)");
    }
    if let Some(platform_id) = query.platform_id {
        sql.push(" AND ")
            .push_bind(platform_id as i32)
            .push(" = ANY(g.platform_ids)");
    }
    if let Some(multiplayer) = query.multiplayer {
        sql.push(" AND (g.game_mode_ids && ")
            .push_bind(MULTIPLAYER_GAME_MODE_IDS)
            .push(") = ")
            .push_bind(multiplayer);
    }

    sql.push(" ORDER BY ");
    match (query.sort_by, query.sort_order) {
        (SortField::FirstReleaseDate, SortOrder::Asc) => {
            sql.push("g.first_release_date ASC");
        }
        (SortField::FirstReleaseDate, SortOrder::Desc) => {
            sql.push("g.first_release_date DESC");
        }
        (SortField::TotalRating, _) => {
            sql.push("g.total_rating DESC NULLS LAST");
        }
        (SortField::Popularity, _) => {
            if let Some(name) = &query.name {
                // These compare the name as typed, not the pattern.
                sql.push("CASE WHEN lower(immutable_unaccent(g.name)) = lower(immutable_unaccent(")
                    .push_bind(name.as_str())
                    .push(")) THEN 0 WHEN p.popularity IS NOT NULL THEN 1")
                    .push(" WHEN starts_with(lower(immutable_unaccent(g.name)), lower(immutable_unaccent(")
                    .push_bind(name.as_str())
                    .push("))) THEN 2 ELSE 3 END, ");
            }
            sql.push("p.popularity DESC NULLS LAST, g.total_rating_count DESC NULLS LAST, g.id");
        }
    }

    sql.push(" LIMIT ")
        .push_bind(i64::from(query.limit))
        .push(" OFFSET ")
        .push_bind(i64::from(query.offset));
    sql
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_wildcards_are_escaped() {
        assert_eq!(escape_like("100%"), r"100\%");
        assert_eq!(escape_like("a_b"), r"a\_b");
    }

    #[test]
    fn escape_character_is_escaped_once() {
        assert_eq!(escape_like(r"a\b"), r"a\\b");
        assert_eq!(escape_like(r"\%_"), r"\\\%\_");
    }

    #[test]
    fn ordinary_names_are_unchanged() {
        assert_eq!(escape_like(""), "");
        assert_eq!(escape_like("Baldur's Gate III: é"), "Baldur's Gate III: é");
    }
}
