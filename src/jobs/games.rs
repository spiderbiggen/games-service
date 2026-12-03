//! Games: the paged sync and the update of a single one.

use crate::convert::game_from_igdb;
use crate::retry;
use chrono::{DateTime, Utc};
use data::PgPool;
use igdb::filter::Condition;
use igdb::models::{
    Game as IgdbGame, GameFields, GameId as IgdbGameId, GameTypeId as IgdbGameTypeId,
};
use igdb::{Filter, Igdb, Limit, QueryBuilder, QueryFields};
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tracing::{debug, error, info, warn};

const CONCURRENCY: u32 = 4;
/// How many id ranges the games after the first page are split into. There are
/// more than workers, so that a dense range doesn't leave the others idle.
const GAME_ID_RANGES: NonZeroU32 = NonZeroU32::new(16).unwrap();
const SYNCED_GAME_TYPES: [IgdbGameTypeId; 4] = [
    IgdbGameTypeId::MAIN_GAME,
    IgdbGameTypeId::STANDALONE_EXPANSION,
    IgdbGameTypeId::REMAKE,
    IgdbGameTypeId::REMASTER,
];
/// Game fields requested on top of the core fields.
const GAME_FIELDS: &[GameFields] = &[
    GameFields::Summary,
    GameFields::Cover,
    GameFields::Genres,
    GameFields::Platforms,
    GameFields::FirstReleaseDate,
    GameFields::GameType,
    GameFields::GameModes,
    GameFields::Themes,
    GameFields::TotalRating,
    GameFields::TotalRatingCount,
];

pub(super) async fn sync_games(
    igdb: &Igdb,
    pool: &PgPool,
    since: Option<DateTime<Utc>>,
) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    // Fixed for the whole sync, so that every page matches the same games.
    let now = Utc::now();

    let first_query = games_page_query(since, now, IdRange::ALL, limit);
    let first_page = retry::igdb_request(|| igdb.query(&first_query)).await?;
    let ranges = remaining_ranges(&first_page, limit, || async move {
        let query = highest_game_query(since, now);
        let games = retry::igdb_request(|| igdb.query(&query)).await?;
        anyhow::Ok(games.first().map(|game| game.id.0.get()))
    })
    .await?;

    let (tx, mut rx) = mpsc::channel::<Vec<IgdbGame>>(CONCURRENCY as usize);
    tx.send(first_page).await?;

    let ranges = Arc::new(Mutex::new(VecDeque::from(ranges)));
    let mut workers = JoinSet::new();
    for worker_id in 0..CONCURRENCY {
        let igdb = igdb.clone();
        let tx = tx.clone();
        let ranges = Arc::clone(&ranges);

        workers.spawn(async move {
            while let Some(range) = next_range(&ranges) {
                let fetch_page = |range| {
                    let query = games_page_query(since, now, range, limit);
                    let igdb = igdb.clone();
                    async move { retry::igdb_request(|| igdb.query(&query)).await }
                };
                if let Err(e) = send_game_pages(range, limit, fetch_page, &tx).await {
                    error!("[worker {worker_id}] IGDB request failed: {e}");
                    return Err(e);
                }
            }
            Ok(())
        });
    }
    drop(tx);

    let mut total = 0usize;
    let mut skipped = 0usize;
    let mut failed_upserts = 0usize;
    while let Some(page) = rx.recv().await {
        let received = page.len();
        let games: Vec<_> = page.into_iter().filter_map(game_from_igdb).collect();
        skipped += received - games.len();

        let failed = data::games::upsert_many(pool, &games).await;
        for (id, e) in &failed {
            warn!("failed to upsert game {id}: {e}", id = id.0);
        }
        failed_upserts += failed.len();
        total += games.len() - failed.len();
        debug!("synced {total} games");
    }

    info!("synced {total} games ({skipped} skipped due to missing required fields)");

    let failed_workers = count_failed_workers(workers).await;
    check_games_sync(failed_workers, failed_upserts)
}

/// The game ids greater than `after`, up to and including `up_to` if it is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdRange {
    after: u32,
    up_to: Option<u32>,
}

impl IdRange {
    const ALL: Self = Self {
        after: 0,
        up_to: None,
    };
}

/// Splits the ids after `after` into at most `parts` ranges of about equal width,
/// based on the `highest` id to sync. The last range has no upper bound, so games
/// added during the sync can still be fetched.
fn split_ids(after: u32, highest: u32, parts: NonZeroU32) -> Vec<IdRange> {
    let span = highest.saturating_sub(after);
    let parts = parts.get().min(span).max(1);
    let width = span / parts;
    (0..parts)
        .map(|part| {
            let start = after + part * width;
            IdRange {
                after: start,
                up_to: (part + 1 < parts).then(|| start + width),
            }
        })
        .collect()
}

/// Returns the id ranges that still have to be fetched after the first page of all
/// games. A page that isn't full is the last one, so `highest_id` is then not called.
async fn remaining_ranges<F, Fut, E>(
    first_page: &[IgdbGame],
    limit: Limit,
    highest_id: F,
) -> Result<Vec<IdRange>, E>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Option<u32>, E>>,
{
    match first_page.last() {
        Some(last) if first_page.len() >= usize::from(limit.get()) => {
            let after = last.id.0.get();
            let highest = highest_id().await?.unwrap_or(after);
            Ok(split_ids(after, highest, GAME_ID_RANGES))
        }
        _ => Ok(Vec::new()),
    }
}

fn next_range(ranges: &Mutex<VecDeque<IdRange>>) -> Option<IdRange> {
    ranges
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop_front()
}

/// Sends every page of games in `range` to `tx`, paging by the last seen id so that
/// games removed during the sync don't shift later pages. `fetch_page` must return
/// the first games in the given range, sorted by id.
///
/// Stops early, without an error, if the receiver is gone.
async fn send_game_pages<F, Fut, E>(
    mut range: IdRange,
    limit: Limit,
    mut fetch_page: F,
    tx: &mpsc::Sender<Vec<IgdbGame>>,
) -> Result<(), E>
where
    F: FnMut(IdRange) -> Fut,
    Fut: Future<Output = Result<Vec<IgdbGame>, E>>,
{
    loop {
        let page = fetch_page(range).await?;
        let is_full = page.len() >= usize::from(limit.get());
        let last_id = page.last().map(|game| game.id.0.get());
        if tx.send(page).await.is_err() {
            return Ok(());
        }
        match last_id {
            Some(id) if is_full => range.after = id,
            _ => return Ok(()),
        }
    }
}

/// Builds the query for the first page of games to sync within `range`.
fn games_page_query(
    since: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    range: IdRange,
    limit: Limit,
) -> QueryBuilder<IgdbGame> {
    let mut filter = games_filter(since, now);
    // IGDB ids start at 1, so no bound is needed to start from the beginning, and
    // an upper bound is never 0.
    if let Some(after) = NonZeroU32::new(range.after) {
        filter = filter.and(Condition::gt(GameFields::id, IgdbGameId(after)));
    }
    if let Some(up_to) = range.up_to.and_then(NonZeroU32::new) {
        filter = filter.and(Condition::lte(GameFields::id, IgdbGameId(up_to)));
    }
    game_query()
        .filter(&filter)
        .sort_asc(&GameFields::Id)
        .limit(limit)
}

/// Builds the query for the game to sync with the highest id.
fn highest_game_query(since: Option<DateTime<Utc>>, now: DateTime<Utc>) -> QueryBuilder<IgdbGame> {
    game_query()
        .filter(&games_filter(since, now))
        .sort_desc(&GameFields::Id)
        .limit(Limit::MIN)
}

/// A game query requesting every field the sync stores.
fn game_query() -> QueryBuilder<IgdbGame> {
    QueryBuilder::new()
        .fields(IgdbGame::core_fields())
        .fields(GAME_FIELDS)
}

/// Builds the IGDB filter for the games to sync.
///
/// With `since` set, this matches games updated or released since then. The release
/// check is needed because unreleased games are excluded, and reaching the release
/// date does not necessarily change `updated_at`.
fn games_filter(since: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Filter<IgdbGame> {
    let filter = eligible_games_filter(now);

    match since {
        None => filter,
        Some(ts) => filter.and(
            Condition::gt(GameFields::updated_at, ts)
                .or(Condition::gte(GameFields::first_release_date, ts)),
        ),
    }
}

/// Matches the games that belong in the database: released, of a synced game type
/// and not a version of another game.
fn eligible_games_filter(now: DateTime<Utc>) -> Filter<IgdbGame> {
    Condition::lt(GameFields::first_release_date, now)
        .and(Condition::any_of(GameFields::game_type, SYNCED_GAME_TYPES))
        .and(Condition::is_null(GameFields::version_parent))
}

/// Matches the game with `id`, only if it is eligible to be synced.
fn single_game_filter(id: NonZeroU32, now: DateTime<Utc>) -> Filter<IgdbGame> {
    Condition::eq(GameFields::id, IgdbGameId(id)).and(eligible_games_filter(now))
}

/// Waits for all workers and returns how many returned an error or panicked.
async fn count_failed_workers<E: 'static>(mut workers: JoinSet<Result<(), E>>) -> usize {
    let mut failed = 0;
    while let Some(result) = workers.join_next().await {
        match result {
            Ok(Ok(())) => {}
            // The worker has already logged its error.
            Ok(Err(_)) => failed += 1,
            Err(e) => {
                error!("games sync worker did not complete: {e}");
                failed += 1;
            }
        }
    }
    failed
}

fn check_games_sync(failed_workers: usize, failed_upserts: usize) -> anyhow::Result<()> {
    anyhow::ensure!(
        failed_workers == 0 && failed_upserts == 0,
        "games sync incomplete: {failed_workers} failed workers, {failed_upserts} failed upserts"
    );
    Ok(())
}

/// Fetches a single game from IGDB by ID and upserts it into the local database.
/// Used for webhook-triggered incremental updates.
///
/// A game that is not eligible to be synced is not added. If it is already stored,
/// it is left unchanged.
pub(crate) async fn sync_single_game(
    igdb: &Igdb,
    pool: &PgPool,
    id: NonZeroU32,
) -> anyhow::Result<()> {
    let filter = single_game_filter(id, Utc::now());
    let builder = game_query().filter(&filter);

    let mut games = retry::igdb_request(|| igdb.query(&builder)).await?;
    match games.pop() {
        Some(game) => match game_from_igdb(game) {
            Some(domain_game) => {
                data::games::upsert(pool, &domain_game).await?;
                info!("upserted game {id} via webhook");
            }
            None => warn!("game {id} from IGDB is missing required fields; skipping"),
        },
        None => warn!("game {id} was not found in IGDB or is not eligible to be synced"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timestamp(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    #[test]
    fn full_sync_filter_has_no_since_condition() {
        let filter = games_filter(None, timestamp(2000));
        assert_eq!(
            &*filter.render(),
            "first_release_date < 2000 & game_type = (0,4,8,9) & version_parent = null"
        );
    }

    #[test]
    fn incremental_filter_matches_updates_or_releases() {
        let filter = games_filter(Some(timestamp(1000)), timestamp(2000));
        assert_eq!(
            &*filter.render(),
            concat!(
                "first_release_date < 2000 & game_type = (0,4,8,9) & version_parent = null",
                " & (updated_at > 1000 | first_release_date >= 1000)"
            )
        );
    }

    #[test]
    fn single_game_filter_only_matches_eligible_games() {
        let id = NonZeroU32::new(42).unwrap();
        let filter = single_game_filter(id, timestamp(2000));
        assert_eq!(
            &*filter.render(),
            concat!(
                "id = 42 & first_release_date < 2000 & game_type = (0,4,8,9)",
                " & version_parent = null"
            )
        );
    }

    fn range(after: u32, up_to: Option<u32>) -> IdRange {
        IdRange { after, up_to }
    }

    #[test]
    fn games_page_query_filters_by_the_id_range() {
        for (up_to, id_filter) in [(None, "id > 5"), (Some(10), "id > 5 & id <= 10")] {
            let query =
                games_page_query(None, timestamp(2000), range(5, up_to), Limit::MAX).build();

            let expected = format!(
                "where first_release_date < 2000 & game_type = (0,4,8,9) \
                 & version_parent = null & {id_filter};"
            );
            assert!(query.contains(&expected), "{query}");
        }
    }

    fn igdb_game(id: u32) -> IgdbGame {
        serde_json::from_value(serde_json::json!({ "id": id })).unwrap()
    }

    const PAGE_OF_TWO: Limit = Limit::new(2).unwrap();

    /// The games IGDB would return for `range`: the first of `ids` in it.
    fn page_of(ids: &[u32], range: IdRange) -> Vec<IgdbGame> {
        ids.iter()
            .copied()
            .filter(|&id| id > range.after && range.up_to.is_none_or(|up_to| id <= up_to))
            .take(usize::from(PAGE_OF_TWO.get()))
            .map(igdb_game)
            .collect()
    }

    /// Pages through `range` of `ids`, removing `removed` after the first request.
    /// Returns the ids received and the number of requests made.
    async fn page_through(
        mut ids: Vec<u32>,
        range: IdRange,
        removed: Option<u32>,
    ) -> (Vec<u32>, usize) {
        let (tx, mut rx) = mpsc::channel(100);
        let mut requests = 0;
        send_game_pages(
            range,
            PAGE_OF_TWO,
            |range| {
                let page = page_of(&ids, range);
                requests += 1;
                ids.retain(|&id| Some(id) != removed);
                async move { Ok::<_, &str>(page) }
            },
            &tx,
        )
        .await
        .unwrap();
        drop(tx);

        let mut received = Vec::new();
        while let Some(page) = rx.recv().await {
            received.extend(page.iter().map(|game| game.id.0.get()));
        }
        (received, requests)
    }

    #[tokio::test]
    async fn removing_a_fetched_game_does_not_skip_a_later_one() {
        let (received, _) = page_through(vec![1, 3, 5, 7, 9], IdRange::ALL, Some(1)).await;
        assert_eq!(received, [1, 3, 5, 7, 9]);
    }

    #[tokio::test]
    async fn game_pages_stay_within_their_range() {
        let (received, requests) = page_through(vec![1, 3, 5, 7, 9], range(1, Some(7)), None).await;
        assert_eq!(received, [3, 5, 7]);
        assert_eq!(requests, 2);
    }

    #[tokio::test]
    async fn full_last_page_needs_one_more_request() {
        let (received, requests) = page_through(vec![1, 3], IdRange::ALL, None).await;
        assert_eq!(received, [1, 3]);
        assert_eq!(requests, 2);
    }

    #[tokio::test]
    async fn empty_range_needs_one_request() {
        let (received, requests) = page_through(vec![1, 9], range(1, Some(8)), None).await;
        assert_eq!(received, [] as [u32; 0]);
        assert_eq!(requests, 1);
    }

    #[tokio::test]
    async fn failed_game_page_is_an_error() {
        let (tx, _rx) = mpsc::channel(1);
        let result = send_game_pages(
            IdRange::ALL,
            PAGE_OF_TWO,
            |_| async { Err("unavailable") },
            &tx,
        )
        .await;
        assert_eq!(result, Err("unavailable"));
    }

    #[test]
    fn split_ranges_are_adjacent_and_the_last_is_open() {
        let ranges = split_ids(10, 110, NonZeroU32::new(3).unwrap());
        assert_eq!(
            ranges,
            [range(10, Some(43)), range(43, Some(76)), range(76, None)]
        );
    }

    #[test]
    fn narrow_id_span_gets_fewer_ranges() {
        let parts = NonZeroU32::new(16).unwrap();
        assert_eq!(
            split_ids(10, 12, parts),
            [range(10, Some(11)), range(11, None)]
        );
        assert_eq!(split_ids(10, 10, parts), [range(10, None)]);
        // The highest id can drop below the first page if games are removed.
        assert_eq!(split_ids(10, 5, parts), [range(10, None)]);
    }

    #[tokio::test]
    async fn short_first_page_has_nothing_left_to_fetch() {
        for first_page in [Vec::new(), vec![igdb_game(4)]] {
            let ranges = remaining_ranges(&first_page, PAGE_OF_TWO, || async {
                Err::<Option<u32>, _>("must not be requested")
            })
            .await;
            assert_eq!(ranges, Ok(Vec::new()));
        }
    }

    #[tokio::test]
    async fn full_first_page_is_followed_by_every_other_game_once() {
        let ids: Vec<u32> = (1..=200).filter(|id| id % 3 != 0).collect();
        let first_page = page_of(&ids, IdRange::ALL);
        let highest = ids.last().copied();

        let ranges = remaining_ranges(&first_page, PAGE_OF_TWO, || async move {
            Ok::<_, &str>(highest)
        })
        .await
        .unwrap();

        assert_eq!(ranges.len(), 16);
        let mut received: Vec<u32> = first_page.iter().map(|game| game.id.0.get()).collect();
        for range in ranges {
            received.extend(page_through(ids.clone(), range, None).await.0);
        }
        assert_eq!(received, ids);
    }

    #[test]
    fn game_page_query_bounds_ids_around_the_sync_filter() {
        let query = games_page_query(
            Some(timestamp(1000)),
            timestamp(2000),
            range(5, Some(10)),
            Limit::MAX,
        )
        .build();
        assert!(query.contains(concat!(
            "(updated_at > 1000 | first_release_date >= 1000)",
            " & id > 5 & id <= 10"
        )));
        assert!(!query.contains("offset"));
    }

    #[test]
    fn game_query_requests_game_modes_and_themes() {
        let query = game_query().build();
        let fields = query
            .strip_prefix("fields ")
            .and_then(|q| q.strip_suffix(';'))
            .unwrap();
        for expected in ["game_modes", "themes"] {
            assert!(fields.split(',').any(|f| f == expected), "{query}");
        }
    }

    #[test]
    fn games_sync_succeeds_without_failures() {
        assert!(check_games_sync(0, 0).is_ok());
    }

    #[test]
    fn games_sync_fails_on_any_failure() {
        assert!(check_games_sync(1, 0).is_err());
        assert!(check_games_sync(0, 1).is_err());
    }

    #[tokio::test]
    async fn successful_workers_are_not_counted() {
        let mut workers = JoinSet::<Result<(), ()>>::new();
        workers.spawn(async { Ok(()) });
        assert_eq!(count_failed_workers(workers).await, 0);
    }

    #[tokio::test]
    async fn failed_and_panicked_workers_are_counted() {
        let mut workers = JoinSet::<Result<(), ()>>::new();
        workers.spawn(async { Ok(()) });
        workers.spawn(async { Err(()) });
        workers.spawn(async { panic!("worker panic") });
        assert_eq!(count_failed_workers(workers).await, 2);
    }
}
