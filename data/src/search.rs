//! One ranked search over games and collections.

use crate::{EROTIC_THEME_ID, Result, games, like};
use domain::{CollectionId, CollectionSummary, Game, SearchResult};
use sqlx::PgPool;
use std::collections::HashMap;

/// Ranks the games and the collections whose name contains `name`, so that one
/// request can serve a search box. A collection scores the summed popularity of its
/// stored games that [`games::list`] lists, so a series ranks above its games.
///
/// The order is the one of [`games::SortField::Popularity`] with a name: exact matches
/// first, then entries with a score, then prefix matches, then the rest. Entries
/// with the same rank go by game rating count and then id, collections before
/// games.
///
/// Collections without a listed game are left out.
///
/// The ranking is not prepared, so that it is planned for each name, as in
/// [`games::list`]: on 228,000 games a generic plan took about twice as long for one
/// and two character names. sqlx's macros always prepare, so it isn't checked at
/// compile time.
pub async fn by_name(pool: &PgPool, name: &str, limit: u32) -> Result<Vec<SearchResult>> {
    /// A ranked hit. `game_count` is only set for collections.
    #[derive(sqlx::FromRow)]
    struct Hit {
        kind: String,
        id: i32,
        name: String,
        slug: String,
        game_count: Option<i64>,
    }

    impl Hit {
        /// `None` for a game that isn't in `games`.
        fn into_result(self, games: &mut HashMap<i32, Game>) -> Option<SearchResult> {
            if self.kind == "game" {
                return games
                    .remove(&self.id)
                    .map(|game| SearchResult::Game(Box::new(game)));
            }
            Some(SearchResult::Collection(CollectionSummary {
                id: CollectionId(self.id as u32),
                name: self.name,
                slug: self.slug,
                game_count: self
                    .game_count
                    .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX)),
            }))
        }
    }

    let hits: Vec<Hit> = sqlx::query_as(include_str!("../queries/search/rank.sql"))
        .bind(like::containing(name)) // $1: LIKE pattern
        .bind(name) // $2: name as typed
        .bind(EROTIC_THEME_ID) // $3: theme of games that are never listed
        .bind(i64::from(limit)) // $4: most results to return
        .persistent(false)
        .fetch_all(pool)
        .await?;

    let game_ids: Vec<i32> = hits
        .iter()
        .filter(|hit| hit.kind == "game")
        .map(|hit| hit.id)
        .collect();
    let mut games: HashMap<i32, Game> = games::by_ids(pool, &game_ids)
        .await?
        .into_iter()
        .map(|game| (game.id.0.get() as i32, game))
        .collect();

    // A game deleted between the two statements is simply missing.
    Ok(hits
        .into_iter()
        .filter_map(|hit| hit.into_result(&mut games))
        .collect())
}
