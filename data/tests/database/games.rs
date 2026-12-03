use crate::{first_page, game, insert, list_ids, timestamp};
use data::PgPool;
use domain::{Game, GameTypeId};
use std::num::NonZeroU32;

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

    let loaded = data::games::by_id(&pool, 1).await.unwrap().unwrap();
    let listed = data::games::list(&pool, first_page()).await.unwrap();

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

    let failed = data::games::upsert_many(&pool, &batch).await;

    assert!(failed.is_empty(), "{failed:?}");
    for expected in &batch {
        let id = expected.id.0.get();
        let loaded = data::games::by_id(&pool, id).await.unwrap().unwrap();
        assert_eq!(format!("{loaded:?}"), format!("{expected:?}"));
    }
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn game_that_cannot_be_saved_does_not_stop_the_others(pool: PgPool) {
    // PostgreSQL text can't hold a NUL character.
    let batch = [game(1, "First"), game(2, "Bad\0name"), game(3, "Third")];

    let failed = data::games::upsert_many(&pool, &batch).await;

    let ids: Vec<u32> = failed.iter().map(|(id, _)| id.0.get()).collect();
    assert_eq!(ids, [2]);
    assert_eq!(list_ids(&pool, first_page()).await, [3, 1]);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn repeated_game_in_a_batch_is_still_saved(pool: PgPool) {
    // One statement can't update a row twice, so these are saved one at a time.
    let batch = [game(1, "Old"), game(1, "New")];

    let failed = data::games::upsert_many(&pool, &batch).await;

    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        data::games::by_id(&pool, 1).await.unwrap().unwrap().name,
        "New"
    );
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn empty_batch_saves_nothing(pool: PgPool) {
    assert!(data::games::upsert_many(&pool, &[]).await.is_empty());
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn upsert_updates_and_delete_removes_a_game(pool: PgPool) {
    insert(&pool, &[game(1, "Old")]).await;
    insert(&pool, &[game(1, "New")]).await;
    assert_eq!(
        data::games::by_id(&pool, 1).await.unwrap().unwrap().name,
        "New"
    );

    data::games::delete(&pool, NonZeroU32::MIN).await.unwrap();

    assert!(data::games::by_id(&pool, 1).await.unwrap().is_none());
}
