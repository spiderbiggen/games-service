use crate::{collection, first_page, game, insert, list_ids, set_popularity};
use data::games::{ListQuery, SortField, SortOrder};
use data::{PgPool, PgPoolOptions};
use domain::{Game, GameTypeId};

fn by_popularity(name: Option<&str>) -> ListQuery {
    ListQuery {
        name: name.map(str::to_owned),
        sort_by: SortField::Popularity,
        ..first_page()
    }
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn games_are_sorted_by_release_date(pool: PgPool) {
    insert(&pool, &[game(2, "B"), game(3, "C"), game(1, "A")]).await;

    assert_eq!(list_ids(&pool, first_page()).await, [3, 2, 1]);
    let ascending = ListQuery {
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
        let query = ListQuery {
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

    let query = ListQuery {
        limit: 1,
        offset: 1,
        ..ListQuery::default()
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

    let kind = ListQuery {
        kind: Some(8),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, kind).await, [5, 4, 3, 1]);

    let name = ListQuery {
        name: Some("ORTA".to_owned()),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, name).await, [5, 4, 2, 1]);

    let genre = ListQuery {
        genre_id: Some(4),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, genre).await, [5, 3, 2, 1]);

    let platform = ListQuery {
        platform_id: Some(6),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, platform).await, [4, 3, 2, 1]);

    // Game 99 is not stored.
    data::collections::replace_all(
        &pool,
        &[
            collection(7, "Portal", &[1, 2, 4, 99]),
            collection(8, "Other", &[3]),
        ],
    )
    .await
    .unwrap();
    let in_collection = |collection_id| ListQuery {
        collection_id: Some(collection_id),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, in_collection(7)).await, [4, 2, 1]);
    assert_eq!(list_ids(&pool, in_collection(9)).await, [] as [u32; 0]);

    let all = ListQuery {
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
    data::collections::replace_all(&pool, &[collection(7, "Portal", &[1])])
        .await
        .unwrap();
    let all_filters = ListQuery {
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
                let query = ListQuery {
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
        let query = ListQuery {
            name: Some(search.to_owned()),
            sort_by: SortField::Popularity,
            ..first_page()
        };
        let ids = list_ids(&pool, query).await;
        assert!(ids.contains(&1), "{search}: {ids:?}");
    }

    let both = ListQuery {
        name: Some("pokemon".to_owned()),
        ..first_page()
    };
    assert_eq!(list_ids(&pool, both).await.len(), 2);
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
    let filtered = |multiplayer| ListQuery {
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
    assert!(data::games::by_id(&pool, 1).await.unwrap().is_some());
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
            let query = ListQuery {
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
        let query = ListQuery {
            sort_order,
            ..by_popularity(None)
        };
        assert_eq!(list_ids(&pool, query).await, [6, 5, 4, 2, 1, 3]);
    }

    let mut paged = Vec::new();
    for offset in [0, 2, 4] {
        let page = ListQuery {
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
