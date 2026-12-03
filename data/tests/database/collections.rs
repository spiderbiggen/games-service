use crate::{collection, first_page, game, insert, list_ids};
use data::PgPool;
use data::games::ListQuery;
use domain::{CollectionId, Game};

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
    data::collections::replace_all(
        &pool,
        &[collection(1, "Old", &[1, 2]), collection(2, "Gone", &[3])],
    )
    .await
    .unwrap();

    data::collections::replace_all(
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
    assert_eq!(data::collections::count(&pool).await.unwrap(), 2);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn failed_collection_replacement_keeps_the_old_collections(pool: PgPool) {
    data::collections::replace_all(&pool, &[collection(1, "Old", &[1])])
        .await
        .unwrap();

    // The repeated game breaks the primary key after the old rows were deleted.
    let result = data::collections::replace_all(&pool, &[collection(2, "New", &[4, 4])]).await;

    assert!(result.is_err());
    let (collections, members) = stored_collections(&pool).await;
    assert_eq!(collections, [(1, "Old".to_owned())]);
    assert_eq!(members, [(1, 1)]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn collection_counts_the_games_its_list_returns(pool: PgPool) {
    let erotic = Game {
        theme_ids: vec![42],
        ..game(1, "Hidden")
    };
    insert(&pool, &[erotic, game(2, "Second"), game(3, "Third")]).await;
    data::collections::replace_all(&pool, &[collection(4, "Series", &[1, 2, 3, 99])])
        .await
        .unwrap();

    let found = data::collections::by_id(&pool, 4).await.unwrap().unwrap();
    let listed = list_ids(
        &pool,
        ListQuery {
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
    data::collections::replace_all(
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
            data::collections::by_id(&pool, id).await.unwrap().is_none(),
            "{id}"
        );
    }
}
