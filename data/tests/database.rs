//! Tests of the repository against `PostgreSQL`.
//!
//! Each test gets its own migrated database, created on the server that
//! `DATABASE_URL` points at. They are ignored so that the other tests run
//! without a database.

use chrono::{DateTime, Utc};
use data::{ListGamesQuery, PgPool, PgPoolOptions, SortField, SortOrder};
use domain::{Collection, CollectionId, Game, GameId, GamePopularity, GameTypeId, SearchResult};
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
        total_rating: Some(87.538_496_692_513_2),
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
async fn games_are_saved_and_updated_as_a_batch(pool: PgPool) {
    insert(&pool, &[game(2, "Old")]).await;
    let batch = [
        Game {
            genre_ids: vec![4, 5, 6],
            summary: Some("Quotes \" and \\ and é".to_owned()),
            ..game(1, "First")
        },
        Game {
            theme_ids: vec![17],
            ..game(2, "New")
        },
    ];

    let failed = data::upsert_games(&pool, &batch).await;

    assert!(failed.is_empty(), "{failed:?}");
    for expected in &batch {
        let id = expected.id.0.get();
        let loaded = data::get_game(&pool, id).await.unwrap().unwrap();
        assert_eq!(format!("{loaded:?}"), format!("{expected:?}"));
    }
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn game_that_cannot_be_saved_does_not_stop_the_others(pool: PgPool) {
    // PostgreSQL text can't hold a NUL character.
    let batch = [game(1, "First"), game(2, "Bad\0name"), game(3, "Third")];

    let failed = data::upsert_games(&pool, &batch).await;

    let ids: Vec<u32> = failed.iter().map(|(id, _)| id.0.get()).collect();
    assert_eq!(ids, [2]);
    assert_eq!(list_ids(&pool, first_page()).await, [3, 1]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn repeated_game_in_a_batch_is_still_saved(pool: PgPool) {
    // One statement can't update a row twice, so these are saved one at a time.
    let batch = [game(1, "Old"), game(1, "New")];

    let failed = data::upsert_games(&pool, &batch).await;

    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(data::get_game(&pool, 1).await.unwrap().unwrap().name, "New");
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn empty_batch_saves_nothing(pool: PgPool) {
    assert!(data::upsert_games(&pool, &[]).await.is_empty());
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

    // Game 99 is not stored.
    data::replace_collections(
        &pool,
        &[
            collection(7, "Portal", &[1, 2, 4, 99]),
            collection(8, "Other", &[3]),
        ],
    )
    .await
    .unwrap();
    let in_collection = |collection_id| ListGamesQuery {
        collection_id: Some(collection_id),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, in_collection(7)).await, [4, 2, 1]);
    assert_eq!(list_ids(&pool, in_collection(9)).await, [] as [u32; 0]);

    let all = ListGamesQuery {
        kind: Some(8),
        name: Some("port".to_owned()),
        genre_id: Some(4),
        platform_id: Some(6),
        collection_id: Some(7),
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
            game_mode_ids: vec![2],
            ..game(1, "Portal")
        }],
    )
    .await;
    data::replace_collections(&pool, &[collection(7, "Portal", &[1])])
        .await
        .unwrap();
    let all_filters = ListGamesQuery {
        collection_id: Some(7),
        kind: Some(0),
        name: Some("port".to_owned()),
        multiplayer: Some(true),
        genre_id: Some(4),
        platform_id: Some(6),
        ..first_page()
    };

    for filters in [first_page(), all_filters] {
        for sort_by in [
            SortField::FirstReleaseDate,
            SortField::TotalRating,
            SortField::Popularity,
        ] {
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

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn name_search_ignores_accents_in_the_name_and_in_the_search(pool: PgPool) {
    insert(&pool, &[game(1, "Pokémon Red"), game(2, "Pokemon Blue")]).await;

    for search in ["pokemon", "POKÉMON", "pokémon", "kemon r"] {
        let query = ListGamesQuery {
            name: Some(search.to_owned()),
            sort_by: SortField::Popularity,
            ..first_page()
        };
        let ids = list_ids(&pool, query).await;
        assert!(ids.contains(&1), "{search}: {ids:?}");
    }

    let both = ListGamesQuery {
        name: Some("pokemon".to_owned()),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, both).await.len(), 2);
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

async fn stored_collections(pool: &PgPool) -> (Vec<(i32, String)>, Vec<(i32, i32)>) {
    let collections = sqlx::query_as("SELECT id, name FROM collections ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap();
    let members = sqlx::query_as(
        "SELECT collection_id, game_id FROM collection_games ORDER BY collection_id, game_id",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    (collections, members)
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn collections_are_replaced_as_a_whole(pool: PgPool) {
    data::replace_collections(
        &pool,
        &[collection(1, "Old", &[1, 2]), collection(2, "Gone", &[3])],
    )
    .await
    .unwrap();

    data::replace_collections(
        &pool,
        &[
            collection(2, "Pokémon", &[9, 3]),
            collection(5, "Empty", &[]),
        ],
    )
    .await
    .unwrap();

    let (collections, members) = stored_collections(&pool).await;
    assert_eq!(
        collections,
        [(2, "Pokémon".to_owned()), (5, "Empty".to_owned())]
    );
    assert_eq!(members, [(2, 3), (2, 9)]);
    assert_eq!(data::count_collections(&pool).await.unwrap(), 2);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn failed_collection_replacement_keeps_the_old_collections(pool: PgPool) {
    data::replace_collections(&pool, &[collection(1, "Old", &[1])])
        .await
        .unwrap();

    // The repeated game breaks the primary key after the old rows were deleted.
    let result = data::replace_collections(&pool, &[collection(2, "New", &[4, 4])]).await;

    assert!(result.is_err());
    let (collections, members) = stored_collections(&pool).await;
    assert_eq!(collections, [(1, "Old".to_owned())]);
    assert_eq!(members, [(1, 1)]);
}

/// What a search returned, as `game 3` or `collection 2 (4 games)`.
async fn search_summary(pool: &PgPool, name: &str, limit: u32) -> Vec<String> {
    data::search(pool, name, limit)
        .await
        .unwrap()
        .into_iter()
        .map(|result| match result {
            SearchResult::Game(game) => format!("game {}", game.id.0),
            SearchResult::Collection(c) => {
                format!("collection {} ({} games)", c.id.0, c.game_count)
            }
        })
        .collect()
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn search_ranks_games_and_collections_together(pool: PgPool) {
    insert(
        &pool,
        &[
            game(1, "Pokémon Red"),
            game(2, "Pokémon Blue"),
            game(3, "Pokémon Snap"),
            game(4, "Pokemon Quest"),
            game(5, "Pokémon"),
            game(6, "Pokémon Stadium"),
        ],
    )
    .await;
    set_popularity(&pool, &[(1, 0.5), (2, 0.25), (3, 0.125)]).await;
    data::replace_collections(
        &pool,
        &[
            collection(10, "Pokémon Series", &[1, 2, 3, 99]),
            collection(11, "Pokémon Spin-offs", &[4]),
            collection(12, "Pokémon", &[1]),
        ],
    )
    .await
    .unwrap();

    // The exact matches come first, the series before the game. The series then outranks its own
    // games, because it adds up their popularity, and collections without a score
    // rank with the games that have none, by prefix. 99 is not stored.
    assert_eq!(
        search_summary(&pool, "pokemon", 10).await,
        [
            "collection 12 (1 games)",
            "game 5",
            "collection 10 (3 games)",
            "game 1",
            "game 2",
            "game 3",
            "collection 11 (1 games)",
            "game 4",
            "game 6",
        ]
    );
    assert_eq!(search_summary(&pool, "POKÉMON SNAP", 10).await, ["game 3"]);
    assert_eq!(search_summary(&pool, "pokemon", 2).await.len(), 2);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn search_hides_what_the_game_list_hides(pool: PgPool) {
    let erotic = Game {
        theme_ids: vec![42],
        ..game(1, "Hidden Game")
    };
    insert(&pool, &[erotic, game(2, "Shown Game"), game(3, "Visible")]).await;
    data::replace_collections(
        &pool,
        &[
            collection(1, "Hidden Series", &[1]),
            collection(2, "Not Stored Series", &[50]),
            collection(3, "Empty Series", &[]),
            collection(4, "Mixed Series", &[1, 2]),
        ],
    )
    .await
    .unwrap();

    assert_eq!(
        search_summary(&pool, "series", 10).await,
        ["collection 4 (1 games)"]
    );
    assert_eq!(search_summary(&pool, "hidden", 10).await, [] as [String; 0]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn search_matches_the_name_literally(pool: PgPool) {
    insert(
        &pool,
        &[game(1, "100% Orange Juice"), game(2, "1000 Orange")],
    )
    .await;
    data::replace_collections(&pool, &[collection(1, "100% Series", &[1])])
        .await
        .unwrap();

    assert_eq!(
        search_summary(&pool, "100%", 10).await,
        ["collection 1 (1 games)", "game 1"]
    );
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn collection_counts_the_games_its_list_returns(pool: PgPool) {
    let erotic = Game {
        theme_ids: vec![42],
        ..game(1, "Hidden")
    };
    insert(&pool, &[erotic, game(2, "Second"), game(3, "Third")]).await;
    data::replace_collections(&pool, &[collection(4, "Series", &[1, 2, 3, 99])])
        .await
        .unwrap();

    let found = data::get_collection(&pool, 4).await.unwrap().unwrap();
    let listed = list_ids(
        &pool,
        ListGamesQuery {
            collection_id: Some(4),
            ..first_page()
        },
    )
    .await;

    assert_eq!(found.id, CollectionId(4));
    assert_eq!(
        (found.name.as_str(), found.slug.as_str()),
        ("Series", "series")
    );
    assert_eq!(listed, [3, 2]);
    assert_eq!(found.game_count as usize, listed.len());
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn collection_without_a_listed_game_is_not_found(pool: PgPool) {
    let erotic = Game {
        theme_ids: vec![42],
        ..game(1, "Hidden")
    };
    insert(&pool, &[erotic]).await;
    data::replace_collections(
        &pool,
        &[
            collection(1, "Hidden", &[1]),
            collection(2, "Not Stored", &[50]),
            collection(3, "Empty", &[]),
        ],
    )
    .await
    .unwrap();

    for id in [1, 2, 3, 4, u32::MAX] {
        assert!(
            data::get_collection(&pool, id).await.unwrap().is_none(),
            "{id}"
        );
    }
}

async fn set_popularity(pool: &PgPool, values: &[(u32, f64)]) {
    let values: Vec<GamePopularity> = values
        .iter()
        .map(|&(id, value)| popularity(id, value))
        .collect();
    data::replace_popularity(pool, &values).await.unwrap();
}

fn by_popularity(name: Option<&str>) -> ListGamesQuery {
    ListGamesQuery {
        name: name.map(str::to_owned),
        sort_by: SortField::Popularity,
        ..first_page()
    }
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn multiplayer_filter_splits_games_by_mode(pool: PgPool) {
    // 1 is single player and 4 is split screen, which don't count by themselves.
    let modes: [&[u32]; 8] = [&[], &[1], &[2], &[3], &[4], &[5], &[6], &[1, 2]];
    let games: Vec<Game> = (1..)
        .zip(modes)
        .map(|(id, modes)| Game {
            game_mode_ids: modes.to_vec(),
            ..game(id, "Game")
        })
        .collect();
    insert(&pool, &games).await;
    let filtered = |multiplayer| ListGamesQuery {
        multiplayer,
        sort_order: SortOrder::Asc,
        ..first_page()
    };

    assert_eq!(list_ids(&pool, filtered(Some(true))).await, [3, 4, 6, 7, 8]);
    assert_eq!(list_ids(&pool, filtered(Some(false))).await, [1, 2, 5]);
    assert_eq!(list_ids(&pool, filtered(None)).await.len(), 8);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn erotic_games_are_hidden_from_lists_only(pool: PgPool) {
    let erotic = Game {
        theme_ids: vec![1, 42],
        ..game(1, "Hidden")
    };
    insert(&pool, &[erotic, game(2, "Shown")]).await;

    assert_eq!(list_ids(&pool, first_page()).await, [2]);
    let hidden = list_ids(&pool, by_popularity(Some("Hidden"))).await;
    assert_eq!(hidden, [] as [u32; 0]);
    assert!(data::get_game(&pool, 1).await.unwrap().is_some());
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn name_is_matched_literally(pool: PgPool) {
    insert(
        &pool,
        &[
            game(1, "100% Orange"),
            game(2, "1000 Orange"),
            game(3, "snake_case"),
            game(4, "snake case"),
            game(5, r"back\slash"),
            game(6, "it's"),
        ],
    )
    .await;

    for (name, expected) in [
        ("100%", 1),
        ("%", 1),
        ("e_c", 3),
        ("_", 3),
        (r"k\s", 5),
        (r"\", 5),
        ("'", 6),
    ] {
        for sort_by in [SortField::FirstReleaseDate, SortField::Popularity] {
            let query = ListGamesQuery {
                sort_by,
                ..by_popularity(Some(name))
            };
            assert_eq!(
                list_ids(&pool, query).await,
                [expected],
                "{name} {sort_by:?}"
            );
        }
    }
    assert_eq!(list_ids(&pool, by_popularity(Some(""))).await.len(), 6);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn popularity_sort_orders_by_value_then_rating_count_then_id(pool: PgPool) {
    let counted = |id, count| Game {
        total_rating_count: Some(count),
        ..game(id, "Game")
    };
    insert(
        &pool,
        &[
            game(1, "Game"),
            counted(2, 5),
            game(3, "Game"),
            counted(4, 9),
            game(5, "Game"),
            game(6, "Game"),
        ],
    )
    .await;
    // 7 isn't stored, as IGDB also has values for games that aren't.
    set_popularity(&pool, &[(5, 0.25), (6, 0.5), (7, 0.75)]).await;

    for sort_order in [SortOrder::Desc, SortOrder::Asc] {
        let query = ListGamesQuery {
            sort_order,
            ..by_popularity(None)
        };
        assert_eq!(list_ids(&pool, query).await, [6, 5, 4, 2, 1, 3]);
    }

    let mut paged = Vec::new();
    for offset in [0, 2, 4] {
        let page = ListGamesQuery {
            limit: 2,
            offset,
            ..by_popularity(None)
        };
        paged.extend(list_ids(&pool, page).await);
    }
    assert_eq!(paged, [6, 5, 4, 2, 1, 3]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn popularity_sort_ranks_name_matches(pool: PgPool) {
    insert(
        &pool,
        &[
            game(1, "Terraria Mine"),
            game(2, "Minesweeper"),
            game(3, "MINE"),
            game(4, "Minecraft"),
            game(5, "Coal Mine"),
        ],
    )
    .await;
    set_popularity(&pool, &[(4, 0.5), (5, 0.25)]).await;

    // Exact, then popular by value, then other prefix matches, then the rest.
    assert_eq!(
        list_ids(&pool, by_popularity(Some("mine"))).await,
        [3, 4, 5, 2, 1]
    );
}

/// A cached statement could get a generic plan, see `list_games`.
#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn list_query_is_not_kept_prepared(pool: PgPool) {
    // One connection, as prepared statements belong to a session.
    let single = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(pool.connect_options().as_ref().clone())
        .await
        .unwrap();

    list_ids(&single, by_popularity(Some("a"))).await;

    let prepared: Vec<String> = sqlx::query_scalar("SELECT statement FROM pg_prepared_statements")
        .fetch_all(&single)
        .await
        .unwrap();
    let kept = prepared.iter().any(|sql| sql.contains("FROM games g"));
    assert!(!kept, "{prepared:?}");
}
