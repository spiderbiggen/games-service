use data::PgPool;
use data::sync_state::{last_games_sync_at, set_last_games_sync_at};
use jiff::Timestamp;

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn sync_time_is_empty_until_set(pool: PgPool) {
    assert_eq!(last_games_sync_at(&pool).await.unwrap(), None);
}

#[sqlx::test]
#[ignore = "needs PostgreSQL"]
async fn sync_time_is_stored_to_the_microsecond(pool: PgPool) {
    // PostgreSQL counts from 2000, so both sides of it are checked. The last time
    // has more digits than are stored.
    for (at, stored) in [
        ("1969-07-20T20:17:40.123456Z", "1969-07-20T20:17:40.123456Z"),
        (
            "2026-12-05T12:34:56.123456789Z",
            "2026-12-05T12:34:56.123456Z",
        ),
    ] {
        set_last_games_sync_at(&pool, at.parse().unwrap())
            .await
            .unwrap();

        assert_eq!(
            last_games_sync_at(&pool).await.unwrap(),
            Some(stored.parse::<Timestamp>().unwrap()),
            "{at}"
        );
    }
}
