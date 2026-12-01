//! Tests of the repository against `PostgreSQL`.
//!
//! Each test gets its own migrated database, created on the server that
//! `DATABASE_URL` points at. They are ignored so that the other tests run
//! without a database.

use chrono::{DateTime, Utc};
use data::{ListGamesQuery, PgPool, SortField, SortOrder};
use domain::{Game, GameId, GamePopularity, GameTypeId};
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
        data::upsert_game(pool, game).await.unwrap();
    }
}

fn first_page() -> ListGamesQuery {
    ListGamesQuery {
        limit: 100,
        ..ListGamesQuery::default()
    }
}

async fn list_ids(pool: &PgPool, query: ListGamesQuery) -> Vec<u32> {
    data::list_games(pool, query)
        .await
        .unwrap()
        .iter()
        .map(|game| game.id.0.get())
        .collect()
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn stored_game_is_returned_unchanged(pool: PgPool) {
    let stored = Game {
        kind: GameTypeId(8),
        summary: Some("Summary".to_owned()),
        cover_image_id: Some("cover".to_owned()),
        genre_ids: vec![4, 5],
        platform_ids: vec![6],
        game_mode_ids: vec![1, 2],
        theme_ids: vec![17],
        total_rating: Some(87.5),
        total_rating_count: Some(12),
        created_at: timestamp(10),
        updated_at: timestamp(20),
        ..game(1, "Name")
    };
    insert(&pool, std::slice::from_ref(&stored)).await;

    let loaded = data::get_game(&pool, 1).await.unwrap().unwrap();
    let listed = data::list_games(&pool, first_page()).await.unwrap();

    let expected = format!("{stored:?}");
    assert_eq!(format!("{loaded:?}"), expected);
    assert_eq!(format!("{listed:?}"), format!("[{expected}]"));
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn upsert_updates_and_delete_removes_a_game(pool: PgPool) {
    insert(&pool, &[game(1, "Old")]).await;
    insert(&pool, &[game(1, "New")]).await;
    assert_eq!(data::get_game(&pool, 1).await.unwrap().unwrap().name, "New");

    data::delete_game(&pool, NonZeroU32::MIN).await.unwrap();

    assert!(data::get_game(&pool, 1).await.unwrap().is_none());
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn games_are_sorted_by_release_date(pool: PgPool) {
    insert(&pool, &[game(2, "B"), game(3, "C"), game(1, "A")]).await;

    assert_eq!(list_ids(&pool, first_page()).await, [3, 2, 1]);
    let ascending = ListGamesQuery {
        sort_order: SortOrder::Asc,
        ..first_page()
    };
    assert_eq!(list_ids(&pool, ascending).await, [1, 2, 3]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn rating_sort_puts_unrated_games_last_in_either_order(pool: PgPool) {
    let rated = |id, rating| Game {
        total_rating: Some(rating),
        ..game(id, "Rated")
    };
    insert(&pool, &[rated(1, 90.0), game(2, "Unrated"), rated(3, 50.0)]).await;

    for sort_order in [SortOrder::Desc, SortOrder::Asc] {
        let query = ListGamesQuery {
            sort_by: SortField::TotalRating,
            sort_order,
            ..first_page()
        };
        assert_eq!(list_ids(&pool, query).await, [1, 3, 2]);
    }
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn limit_and_offset_select_a_page(pool: PgPool) {
    insert(&pool, &[game(1, "A"), game(2, "B"), game(3, "C")]).await;

    let query = ListGamesQuery {
        limit: 1,
        offset: 1,
        ..ListGamesQuery::default()
    };

    assert_eq!(list_ids(&pool, query).await, [2]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn filters_apply_alone_and_together(pool: PgPool) {
    // Game 1 matches every filter, and each of the others misses exactly one.
    let matching = |id| Game {
        kind: GameTypeId(8),
        genre_ids: vec![4],
        platform_ids: vec![6],
        ..game(id, "Portal")
    };
    insert(
        &pool,
        &[
            matching(1),
            Game {
                kind: GameTypeId(0),
                ..matching(2)
            },
            Game {
                name: "Other".to_owned(),
                ..matching(3)
            },
            Game {
                genre_ids: vec![5],
                ..matching(4)
            },
            Game {
                platform_ids: Vec::new(),
                ..matching(5)
            },
        ],
    )
    .await;

    let kind = ListGamesQuery {
        kind: Some(8),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, kind).await, [5, 4, 3, 1]);

    let name = ListGamesQuery {
        name: Some("ORTA".to_owned()),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, name).await, [5, 4, 2, 1]);

    let genre = ListGamesQuery {
        genre_id: Some(4),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, genre).await, [5, 3, 2, 1]);

    let platform = ListGamesQuery {
        platform_id: Some(6),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, platform).await, [4, 3, 2, 1]);

    let all = ListGamesQuery {
        kind: Some(8),
        name: Some("port".to_owned()),
        genre_id: Some(4),
        platform_id: Some(6),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, all).await, [1]);
}

/// The query is built at runtime, so this is what shows that every variant is valid.
#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn every_sort_runs_with_no_filters_and_with_all_of_them(pool: PgPool) {
    insert(
        &pool,
        &[Game {
            genre_ids: vec![4],
            platform_ids: vec![6],
            ..game(1, "Portal")
        }],
    )
    .await;
    let all_filters = ListGamesQuery {
        kind: Some(0),
        name: Some("port".to_owned()),
        genre_id: Some(4),
        platform_id: Some(6),
        ..first_page()
    };

    for filters in [first_page(), all_filters] {
        for sort_by in [SortField::FirstReleaseDate, SortField::TotalRating] {
            for sort_order in [SortOrder::Desc, SortOrder::Asc] {
                let query = ListGamesQuery {
                    sort_by,
                    sort_order,
                    ..filters.clone()
                };
                assert_eq!(list_ids(&pool, query.clone()).await, [1], "{query:?}");
            }
        }
    }
}

fn popularity(game_id: u32, popularity: f64) -> GamePopularity {
    GamePopularity {
        game_id: GameId(NonZeroU32::new(game_id).unwrap()),
        popularity,
    }
}

async fn stored_popularity(pool: &PgPool) -> Vec<(i32, f64)> {
    sqlx::query_as("SELECT game_id, popularity FROM game_popularity ORDER BY game_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn popularity_is_replaced_as_a_whole(pool: PgPool) {
    data::replace_popularity(&pool, &[popularity(1, 0.5), popularity(2, 0.25)])
        .await
        .unwrap();

    data::replace_popularity(&pool, &[popularity(2, 0.75), popularity(3, 0.125)])
        .await
        .unwrap();

    assert_eq!(stored_popularity(&pool).await, [(2, 0.75), (3, 0.125)]);
    assert_eq!(data::count_popularity(&pool).await.unwrap(), 2);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn failed_popularity_replacement_keeps_the_old_values(pool: PgPool) {
    data::replace_popularity(&pool, &[popularity(1, 0.5)])
        .await
        .unwrap();

    // The repeated game breaks the primary key after the old rows were deleted.
    let result = data::replace_popularity(&pool, &[popularity(2, 0.25), popularity(2, 0.75)]).await;

    assert!(result.is_err());
    assert_eq!(stored_popularity(&pool).await, [(1, 0.5)]);
}
