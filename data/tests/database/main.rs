//! Tests of the repository against `PostgreSQL`.
//!
//! Each test gets its own migrated database, created on the server that
//! `DATABASE_URL` points at. They are ignored so that the other tests run
//! without a database.

mod collections;
mod games;
mod list;
mod popularity;
mod search;

use chrono::{DateTime, Utc};
use data::PgPool;
use data::games::ListQuery;
use domain::{Collection, CollectionId, Game, GameId, GamePopularity, GameTypeId};
use std::num::NonZeroU32;

fn timestamp(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap()
}

/// A game released `id` seconds after the epoch, so a higher id is a newer game.
fn game(id: u32, name: &str) -> Game {
    Game {
        id: GameId(NonZeroU32::new(id).unwrap()),
        kind: GameTypeId(0),
        slug: format!("game-{id}"),
        name: name.to_owned(),
        summary: None,
        cover_image_id: None,
        genre_ids: Vec::new(),
        platform_ids: Vec::new(),
        game_mode_ids: Vec::new(),
        theme_ids: Vec::new(),
        first_release_date: timestamp(i64::from(id)),
        total_rating: None,
        total_rating_count: None,
        created_at: timestamp(0),
        updated_at: timestamp(0),
    }
}

async fn insert(pool: &PgPool, games: &[Game]) {
    for game in games {
        data::games::upsert(pool, game).await.unwrap();
    }
}

fn first_page() -> ListQuery {
    ListQuery {
        limit: 100,
        ..ListQuery::default()
    }
}

async fn list_ids(pool: &PgPool, query: ListQuery) -> Vec<u32> {
    data::games::list(pool, query)
        .await
        .unwrap()
        .iter()
        .map(|game| game.id.0.get())
        .collect()
}

fn popularity(game_id: u32, popularity: f64) -> GamePopularity {
    GamePopularity {
        game_id: GameId(NonZeroU32::new(game_id).unwrap()),
        popularity,
    }
}

fn collection(id: u32, name: &str, game_ids: &[u32]) -> Collection {
    Collection {
        id: CollectionId(id),
        name: name.to_owned(),
        slug: name.to_lowercase(),
        game_ids: game_ids
            .iter()
            .map(|&id| GameId(NonZeroU32::new(id).unwrap()))
            .collect(),
    }
}

async fn set_popularity(pool: &PgPool, values: &[(u32, f64)]) {
    let values: Vec<GamePopularity> = values
        .iter()
        .map(|&(id, value)| popularity(id, value))
        .collect();
    data::popularity::replace_all(pool, &values).await.unwrap();
}
