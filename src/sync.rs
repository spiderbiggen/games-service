use crate::convert::{game_from_igdb, game_type_from_igdb};
use crate::retry;
use chrono::{DateTime, Utc};
use data::PgPool;
use domain::{
    Collection, CollectionId, GameId, GamePopularity, Genre, GenreId, Platform, PlatformId,
};
use igdb::filter::Condition;
use igdb::models::{
    Collection as IgdbCollection, CollectionFields, CollectionId as IgdbCollectionId,
    Game as IgdbGame, GameFields, GameId as IgdbGameId, GameType as IgdbGameType, GameTypeFields,
    GameTypeId as IgdbGameTypeId, Genre as IgdbGenre, GenreFields, Platform as IgdbPlatform,
    PlatformFields, PopularityPrimitive, PopularityPrimitiveFields, PopularityPrimitiveId,
    PopularityTypeId,
};
use igdb::{Filter, Igdb, Limit, QueryBuilder, QueryFields};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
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

/// Syncs popularity, collections, game types, genres, platforms, and games from IGDB into the local database.
///
/// Popularity is replaced in full on every run, because it can change without a game
/// being updated. It runs first, and a failure is only logged: it keeps the previous
/// values and does not affect the rest of the sync.
///
/// Collections are handled the same way: they are fetched in full on every run, because
/// a collection changes when its games do, and a failure keeps the previous ones.
///
/// On the first run (no prior sync recorded) a full sync is performed.
/// On subsequent runs only games that were updated or released since the last
/// successful sync are fetched — this is the incremental path.
///
/// The sync time is only recorded if every game request and upsert succeeded,
/// so a failed run is covered again by the next one.
///
/// Deletions cannot be detected via polling; they are handled by IGDB webhooks.
///
/// Game types, genres, and platforms are always fully synced (they are small and change rarely).
pub async fn run_sync(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    if let Err(e) = sync_popularity(igdb, pool).await {
        error!("popularity sync failed, keeping the previous values: {e}");
    }
    if let Err(e) = sync_collections(igdb, pool).await {
        error!("collection sync failed, keeping the previous collections: {e}");
    }

    let since = data::sync_state::last_games_sync_at(pool).await?;
    let sync_started_at = Utc::now();

    match since {
        None => info!("starting full sync (no prior sync recorded)"),
        Some(ts) => info!("starting incremental sync (updates and releases since {ts})"),
    }

    sync_genres(igdb, pool).await?;
    sync_platforms(igdb, pool).await?;
    sync_game_types(igdb, pool).await?;
    sync_games(igdb, pool, since).await?;

    data::sync_state::set_last_games_sync_at(pool, sync_started_at).await?;
    info!("sync complete");
    Ok(())
}

async fn sync_popularity(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let primitives = fetch_all_popularity(limit, |last_id| async move {
        let builder = popularity_query(last_id, limit);
        retry::igdb_request(|| igdb.query(&builder)).await
    })
    .await?;
    let popularity = popularity_from_igdb(primitives);

    let stored = data::popularity::count(pool).await?;
    check_popularity_replacement(popularity.len(), stored)?;
    data::popularity::replace_all(pool, &popularity).await?;

    info!("synced popularity of {} games", popularity.len());
    Ok(())
}

/// Builds the query for the page of popularity values that follows `last_id`.
fn popularity_query(last_id: u32, limit: Limit) -> QueryBuilder<PopularityPrimitive> {
    let filter = Condition::eq(
        PopularityPrimitiveFields::popularity_type,
        PopularityTypeId::PLAYING,
    )
    .and(Condition::gt(
        PopularityPrimitiveFields::id,
        PopularityPrimitiveId(last_id),
    ));
    QueryBuilder::new()
        .fields(PopularityPrimitive::core_fields())
        .filter(&filter)
        .sort_asc(&PopularityPrimitiveFields::Id)
        .limit(limit)
}

/// Fetches every page of values, paging by the last seen id so that values added
/// or removed during the fetch don't shift the pages. `fetch_page` must return
/// the values after the given id, sorted by id.
///
/// Fails if any page fails, so a partial result is never returned.
async fn fetch_all_popularity<F, Fut, E>(
    limit: Limit,
    mut fetch_page: F,
) -> Result<Vec<PopularityPrimitive>, E>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Vec<PopularityPrimitive>, E>>,
{
    let mut all = Vec::new();
    let mut last_id = 0;
    loop {
        let page = fetch_page(last_id).await?;
        let is_full = page.len() >= usize::from(limit.get());
        all.extend(page);
        match all.last() {
            Some(primitive) if is_full => last_id = primitive.id.0,
            _ => return Ok(all),
        }
    }
}

/// Converts popularity values to one per game, ordered by game id. Values without
/// a game id or a positive value carry no information and are dropped.
fn popularity_from_igdb(src: Vec<PopularityPrimitive>) -> Vec<GamePopularity> {
    let by_game: BTreeMap<NonZeroU32, f64> = src
        .into_iter()
        .filter_map(|p| {
            let game_id = p.game_id?.0;
            let value = p.value.filter(|v| v.is_finite() && *v > 0.0)?;
            Some((game_id, value))
        })
        .collect();

    by_game
        .into_iter()
        .map(|(game_id, popularity)| GamePopularity {
            game_id: GameId(game_id),
            popularity,
        })
        .collect()
}

/// Decides whether a complete fetch may replace the stored popularity values.
///
/// An empty or much smaller result more likely means IGDB's data is incomplete
/// than that so many games lost their popularity.
fn check_popularity_replacement(fetched: usize, stored: u64) -> anyhow::Result<()> {
    anyhow::ensure!(fetched > 0, "IGDB returned no popularity values");
    let fetched = u64::try_from(fetched)?;
    anyhow::ensure!(
        fetched.saturating_mul(2) >= stored,
        "IGDB returned {fetched} popularity values, less than half of the {stored} stored"
    );
    Ok(())
}

async fn sync_collections(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let igdb_collections = fetch_all_collections(limit, |last_id| async move {
        let builder = collections_query(last_id, limit);
        retry::igdb_request(|| igdb.query(&builder)).await
    })
    .await?;
    let collections = collections_from_igdb(igdb_collections);

    let stored = data::collections::count(pool).await?;
    check_collections_replacement(collections.len(), stored)?;
    data::collections::replace_all(pool, &collections).await?;

    info!("synced {} collections", collections.len());
    Ok(())
}

/// Builds the query for the page of collections that follows `last_id`.
fn collections_query(last_id: u32, limit: Limit) -> QueryBuilder<IgdbCollection> {
    let filter = Condition::gt(CollectionFields::id, IgdbCollectionId(last_id));
    QueryBuilder::new()
        .fields(IgdbCollection::core_fields())
        .filter(&filter)
        .sort_asc(&CollectionFields::Id)
        .limit(limit)
}

/// Fetches every page of collections, paging by the last seen id so that
/// collections added or removed during the fetch don't shift the pages.
/// `fetch_page` must return the collections after the given id, sorted by id.
///
/// Fails if any page fails, so a partial result is never returned.
async fn fetch_all_collections<F, Fut, E>(
    limit: Limit,
    mut fetch_page: F,
) -> Result<Vec<IgdbCollection>, E>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Vec<IgdbCollection>, E>>,
{
    let mut all = Vec::new();
    let mut last_id = 0;
    loop {
        let page = fetch_page(last_id).await?;
        let is_full = page.len() >= usize::from(limit.get());
        all.extend(page);
        match all.last() {
            Some(collection) if is_full => last_id = collection.id.0,
            _ => return Ok(all),
        }
    }
}

/// Converts collections that have a name and a slug, with each game once, in id order.
fn collections_from_igdb(src: Vec<IgdbCollection>) -> Vec<Collection> {
    let by_id: BTreeMap<u32, Collection> = src
        .into_iter()
        .filter_map(|c| {
            let game_ids: BTreeSet<NonZeroU32> = c.games.iter().map(|id| id.0).collect();
            let collection = Collection {
                id: CollectionId(c.id.0),
                name: c.name?.into(),
                slug: c.slug?.into(),
                game_ids: game_ids.into_iter().map(GameId).collect(),
            };
            Some((c.id.0, collection))
        })
        .collect();
    by_id.into_values().collect()
}

/// Decides whether a complete fetch may replace the stored collections, on the same
/// grounds as [`check_popularity_replacement`].
fn check_collections_replacement(fetched: usize, stored: u64) -> anyhow::Result<()> {
    anyhow::ensure!(fetched > 0, "IGDB returned no collections");
    let fetched = u64::try_from(fetched)?;
    anyhow::ensure!(
        fetched.saturating_mul(2) >= stored,
        "IGDB returned {fetched} collections, less than half of the {stored} stored"
    );
    Ok(())
}

async fn sync_genres(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let limit_usize = limit.get() as usize;
    let mut offset: u32 = 0;
    let builder = QueryBuilder::<IgdbGenre>::new()
        .fields(IgdbGenre::core_fields())
        .sort_asc(&GenreFields::Id)
        .limit(limit);
    let mut total = 0usize;

    loop {
        let current_builder = builder.clone().offset(offset);
        let genres = retry::igdb_request(|| igdb.query(&current_builder)).await?;
        let received = genres.len();

        for g in genres {
            match genre_from_igdb(g) {
                Some(genre) => {
                    if let Err(e) = data::genres::upsert(pool, &genre).await {
                        warn!("failed to upsert genre {}: {e}", genre.id.0);
                    }
                }
                None => warn!("skipping genre with missing name"),
            }
        }

        total += received;
        if received < limit_usize {
            break;
        }
        offset += u32::from(limit.get());
    }

    info!("synced {total} genres");
    Ok(())
}

async fn sync_platforms(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let limit_usize = limit.get() as usize;
    let mut offset: u32 = 0;
    let builder = QueryBuilder::<IgdbPlatform>::new()
        .fields(IgdbPlatform::core_fields())
        .sort_asc(&PlatformFields::Id)
        .limit(limit);
    let mut total = 0usize;

    loop {
        let current_builder = builder.clone().offset(offset);
        let platforms = retry::igdb_request(|| igdb.query(&current_builder)).await?;
        let received = platforms.len();

        for p in platforms {
            match platform_from_igdb(p) {
                Some(platform) => {
                    if let Err(e) = data::platforms::upsert(pool, &platform).await {
                        warn!("failed to upsert platform {}: {e}", platform.id.0);
                    }
                }
                None => warn!("skipping platform with missing name"),
            }
        }

        total += received;
        if received < limit_usize {
            break;
        }
        offset += u32::from(limit.get());
    }

    info!("synced {total} platforms");
    Ok(())
}

async fn sync_game_types(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let limit_usize = limit.get() as usize;
    let mut offset: u32 = 0;
    let builder = QueryBuilder::<IgdbGameType>::new()
        .fields(IgdbGameType::core_fields())
        .sort_asc(&GameTypeFields::Id)
        .limit(limit);
    let mut total = 0usize;

    loop {
        let current_builder = builder.clone().offset(offset);
        let game_types = retry::igdb_request(|| igdb.query(&current_builder)).await?;
        let received = game_types.len();

        for gt in game_types {
            match game_type_from_igdb(gt) {
                Some(game_type) => {
                    if let Err(e) = data::game_types::upsert(pool, &game_type).await {
                        warn!("failed to upsert game_type {}: {e}", game_type.id.0);
                    }
                }
                None => warn!("skipping game_type with missing name"),
            }
        }

        total += received;
        if received < limit_usize {
            break;
        }
        offset += u32::from(limit.get());
    }

    info!("synced {total} game_types");
    Ok(())
}

async fn sync_games(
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
pub async fn sync_single_game(igdb: &Igdb, pool: &PgPool, id: NonZeroU32) -> anyhow::Result<()> {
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

fn genre_from_igdb(src: IgdbGenre) -> Option<Genre> {
    Some(Genre {
        id: GenreId(src.id.0),
        name: src.name?.into(),
    })
}

fn platform_from_igdb(src: IgdbPlatform) -> Option<Platform> {
    Some(Platform {
        id: PlatformId(src.id.0),
        name: src.name?.into(),
    })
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

    fn primitive(id: u32, game_id: Option<u32>, value: Option<f64>) -> PopularityPrimitive {
        PopularityPrimitive {
            id: PopularityPrimitiveId(id),
            game_id: game_id.map(|id| igdb::models::GameId(NonZeroU32::new(id).unwrap())),
            popularity_type: Some(PopularityTypeId::PLAYING),
            value,
            calculated_at: None,
        }
    }

    fn page(ids: impl IntoIterator<Item = u32>) -> Vec<PopularityPrimitive> {
        ids.into_iter()
            .map(|id| primitive(id, Some(id), Some(0.5)))
            .collect()
    }

    /// Fetches from `pages` with a page size of 2, recording the requested ids.
    async fn fetch_pages(
        pages: Vec<Result<Vec<PopularityPrimitive>, &'static str>>,
    ) -> (Result<Vec<u32>, &'static str>, Vec<u32>) {
        let mut pages = pages.into_iter();
        let mut requested = Vec::new();
        let result = fetch_all_popularity(Limit::new(2).unwrap(), |last_id| {
            requested.push(last_id);
            std::future::ready(pages.next().unwrap())
        })
        .await
        .map(|all| all.iter().map(|p| p.id.0).collect());
        (result, requested)
    }

    #[tokio::test]
    async fn pages_continue_after_the_last_id_until_a_short_page() {
        let (result, requested) =
            fetch_pages(vec![Ok(page([3, 7])), Ok(page([8, 20])), Ok(page([21]))]).await;
        assert_eq!(result.unwrap(), [3, 7, 8, 20, 21]);
        assert_eq!(requested, [0, 7, 20]);
    }

    #[tokio::test]
    async fn an_empty_page_ends_the_fetch() {
        let (result, requested) = fetch_pages(vec![Ok(page([3, 7])), Ok(page([]))]).await;
        assert_eq!(result.unwrap(), [3, 7]);
        assert_eq!(requested, [0, 7]);
    }

    #[tokio::test]
    async fn a_failed_page_fails_the_whole_fetch() {
        let (result, _) = fetch_pages(vec![Ok(page([3, 7])), Err("unavailable")]).await;
        assert_eq!(result, Err("unavailable"));
    }

    #[test]
    fn popularity_has_one_value_per_game() {
        let popularity = popularity_from_igdb(vec![
            primitive(1, Some(20), Some(0.25)),
            primitive(2, Some(10), Some(0.5)),
            primitive(3, Some(20), Some(0.75)),
        ]);
        let values: Vec<(u32, f64)> = popularity
            .iter()
            .map(|p| (p.game_id.0.get(), p.popularity))
            .collect();
        assert_eq!(values, [(10, 0.5), (20, 0.75)]);
    }

    #[test]
    fn popularity_without_information_is_dropped() {
        let popularity = popularity_from_igdb(vec![
            primitive(1, None, Some(0.5)),
            primitive(3, Some(3), None),
            primitive(4, Some(4), Some(0.0)),
            primitive(5, Some(5), Some(-1.0)),
            primitive(6, Some(6), Some(f64::NAN)),
        ]);
        assert!(popularity.is_empty());
    }

    #[test]
    fn popularity_value_is_read_from_igdb_json() {
        let primitive: PopularityPrimitive = serde_json::from_str(
            r#"{"id":4434,"game_id":17269,"popularity_type":3,
                "value":0.007328996874158,"calculated_at":1795914271}"#,
        )
        .unwrap();
        assert_eq!(primitive.game_id.map(|id| id.0.get()), Some(17269));
        assert_eq!(primitive.value, Some(0.007_328_996_874_158));
        assert_eq!(primitive.calculated_at, Some(timestamp(1_795_914_271)));
    }

    fn igdb_collection(id: u32, name: Option<&str>, games: &[u32]) -> IgdbCollection {
        let games: Vec<String> = games.iter().map(u32::to_string).collect();
        let name = name.map_or_else(String::new, |n| format!(r#""name":"{n}","#));
        serde_json::from_str(&format!(
            r#"{{"id":{id},{name}"slug":"slug-{id}","games":[{}]}}"#,
            games.join(",")
        ))
        .unwrap()
    }

    #[test]
    fn collections_keep_each_game_once_in_order() {
        let collections = collections_from_igdb(vec![
            igdb_collection(9, Some("Nine"), &[5, 3, 5]),
            igdb_collection(2, Some("Two"), &[]),
        ]);
        let summary: Vec<(u32, Vec<u32>)> = collections
            .iter()
            .map(|c| (c.id.0, c.game_ids.iter().map(|g| g.0.get()).collect()))
            .collect();
        assert_eq!(summary, [(2, vec![]), (9, vec![3, 5])]);
    }

    #[test]
    fn collection_without_a_name_is_dropped() {
        let collections = collections_from_igdb(vec![
            igdb_collection(1, None, &[1]),
            igdb_collection(2, Some("Two"), &[1]),
        ]);
        assert_eq!(collections.len(), 1);
        assert_eq!(collections[0].name, "Two");
    }

    #[test]
    fn collections_query_selects_the_page_after_an_id() {
        let query = collections_query(7, Limit::MAX).build();
        assert!(query.contains("where id > 7;"), "{query}");
        assert!(query.contains("sort id asc"), "{query}");
    }

    async fn fetch_collection_pages(
        limit: u16,
        pages: Vec<Result<Vec<IgdbCollection>, &'static str>>,
    ) -> (Result<Vec<IgdbCollection>, &'static str>, Vec<u32>) {
        let pages = Mutex::new(VecDeque::from(pages));
        let requested = Mutex::new(Vec::new());
        let result = fetch_all_collections(Limit::new(limit).unwrap(), |last_id| {
            requested.lock().unwrap().push(last_id);
            let page = pages.lock().unwrap().pop_front().unwrap_or(Ok(Vec::new()));
            async move { page }
        })
        .await;
        (result, requested.into_inner().unwrap())
    }

    fn collection_page(ids: &[u32]) -> Vec<IgdbCollection> {
        ids.iter()
            .map(|&id| igdb_collection(id, Some("Name"), &[]))
            .collect()
    }

    #[tokio::test]
    async fn collection_pages_continue_after_the_last_id_until_a_short_page() {
        let (result, requested) = fetch_collection_pages(
            2,
            vec![Ok(collection_page(&[1, 4])), Ok(collection_page(&[6]))],
        )
        .await;
        assert_eq!(result.unwrap().len(), 3);
        assert_eq!(requested, [0, 4]);
    }

    #[tokio::test]
    async fn a_failed_collection_page_fails_the_whole_fetch() {
        let (result, _) =
            fetch_collection_pages(2, vec![Ok(collection_page(&[1, 2])), Err("boom")]).await;
        assert_eq!(result.err(), Some("boom"));
    }

    #[test]
    fn empty_or_much_smaller_collections_never_replace() {
        assert!(check_collections_replacement(0, 0).is_err());
        assert!(check_collections_replacement(49, 100).is_err());
        assert!(check_collections_replacement(50, 100).is_ok());
        assert!(check_collections_replacement(1, 0).is_ok());
    }

    #[test]
    fn empty_popularity_never_replaces() {
        assert!(check_popularity_replacement(0, 0).is_err());
        assert!(check_popularity_replacement(0, 100).is_err());
    }

    #[test]
    fn much_smaller_popularity_does_not_replace() {
        assert!(check_popularity_replacement(49, 100).is_err());
        assert!(check_popularity_replacement(50, 101).is_err());
    }

    #[test]
    fn complete_popularity_replaces() {
        assert!(check_popularity_replacement(1, 0).is_ok());
        assert!(check_popularity_replacement(50, 100).is_ok());
        assert!(check_popularity_replacement(200, 100).is_ok());
    }

    #[test]
    fn popularity_query_selects_playing_values_after_an_id() {
        let query = popularity_query(7, Limit::MAX).build();
        assert!(
            query.contains("where popularity_type = 3 & id > 7;"),
            "{query}"
        );
        assert!(query.contains("sort id asc;"), "{query}");
        assert!(query.contains("limit 500;"), "{query}");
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
