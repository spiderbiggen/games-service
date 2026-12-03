use crate::models::GameRow;
use crate::{EROTIC_THEME_ID, Result, like};
use domain::Game;
use sqlx::{PgPool, Postgres, QueryBuilder};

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

/// What [`list`] returns: the filters, the order and the page.
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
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
    /// Keeps the games of this collection.
    pub collection_id: Option<u32>,
    pub sort_by: SortField,
    pub sort_order: SortOrder,
}

/// IGDB's Multiplayer, Co-operative, Massively Multiplayer Online and Battle
/// Royale game modes.
const MULTIPLAYER_GAME_MODE_IDS: [i32; 4] = [2, 3, 5, 6];

/// Lists the games matching the filters. Games with the erotic theme are never listed.
///
/// The statement isn't cached, so `PostgreSQL` plans it for the actual values. A
/// cached statement may get a generic plan, which uses the name search index even
/// for names too short to benefit and is then many times slower.
pub async fn list(pool: &PgPool, query: ListQuery) -> Result<Vec<Game>> {
    let rows: Vec<GameRow> = build_query(&query)
        .build_query_as()
        .persistent(false)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .filter_map(|r| Game::try_from(r).ok())
        .collect())
}

/// Builds the query behind [`list`], with only the filters in use.
///
/// It isn't checked at compile time, so the database tests run every sort and
/// filter. Only fixed text may be pushed as SQL: bind every value.
fn build_query(query: &ListQuery) -> QueryBuilder<Postgres> {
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
            .push_bind(like::containing(name))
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
    if let Some(collection_id) = query.collection_id {
        sql.push(" AND g.id IN (SELECT game_id FROM collection_games WHERE collection_id = ")
            .push_bind(collection_id as i32)
            .push(")");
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
