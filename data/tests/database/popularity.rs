use crate::popularity;
use data::PgPool;

async fn stored_popularity(pool: &PgPool) -> Vec<(i32, f64)> {
    sqlx::query_as("SELECT game_id, popularity FROM game_popularity ORDER BY game_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn popularity_is_replaced_as_a_whole(pool: PgPool) {
    data::popularity::replace_all(&pool, &[popularity(1, 0.5), popularity(2, 0.25)])
        .await
        .unwrap();

    data::popularity::replace_all(&pool, &[popularity(2, 0.75), popularity(3, 0.125)])
        .await
        .unwrap();

    assert_eq!(stored_popularity(&pool).await, [(2, 0.75), (3, 0.125)]);
    assert_eq!(data::popularity::count(&pool).await.unwrap(), 2);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn failed_popularity_replacement_keeps_the_old_values(pool: PgPool) {
    data::popularity::replace_all(&pool, &[popularity(1, 0.5)])
        .await
        .unwrap();

    // The repeated game breaks the primary key after the old rows were deleted.
    let result =
        data::popularity::replace_all(&pool, &[popularity(2, 0.25), popularity(2, 0.75)]).await;

    assert!(result.is_err());
    assert_eq!(stored_popularity(&pool).await, [(1, 0.5)]);
}
