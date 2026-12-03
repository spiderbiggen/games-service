use crate::{collection, game, insert, set_popularity};
use data::PgPool;
use domain::{Game, SearchResult};

/// What a search returned, as `game 3` or `collection 2 (4 games)`.
async fn search_summary(pool: &PgPool, name: &str, limit: u32) -> Vec<String> {
    data::search::by_name(pool, name, limit)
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
    data::collections::replace_all(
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
    data::collections::replace_all(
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
    data::collections::replace_all(&pool, &[collection(1, "100% Series", &[1])])
        .await
        .unwrap();

    assert_eq!(
        search_summary(&pool, "100%", 10).await,
        ["collection 1 (1 games)", "game 1"]
    );
}
