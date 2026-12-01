use crate::convert::{game_from_igdb, game_type_from_igdb};
use chrono::{DateTime, Utc};
use data::PgPool;
use domain::{GameId, GamePopularity, Genre, GenreId, Platform, PlatformId};
use igdb::filter::Condition;
use igdb::models::{
    Game as IgdbGame, GameFields, GameType as IgdbGameType, GameTypeFields, Genre as IgdbGenre,
    GenreFields, Platform as IgdbPlatform, PlatformFields, PopularityPrimitive,
    PopularityPrimitiveFields,
};
use igdb::{Filter, Igdb, Limit, QueryBuilder, QueryFields};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tracing::{debug, error, info, warn};

const CONCURRENCY: u32 = 4;
/// Main Game (0), Standalone Expansion (4), Remake (8), Remaster (9)
const SYNCED_GAME_TYPES: [u32; 4] = [0, 4, 8, 9];
/// IGDB's "Playing" popularity type: additions to users' "Playing" lists.
const PLAYING_POPULARITY_TYPE: u32 = 3;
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

/// Syncs popularity, game types, genres, platforms, and games from IGDB into the local database.
///
/// Popularity is replaced in full on every run, because it can change without a game
/// being updated. It runs first, and a failure is only logged: it keeps the previous
/// values and does not affect the rest of the sync.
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
pub async fn run_sync(igdb: &Igdb<'static>, pool: &PgPool) -> anyhow::Result<()> {
    if let Err(e) = sync_popularity(igdb, pool).await {
        error!("popularity sync failed, keeping the previous values: {e}");
    }

    let since = data::get_last_games_sync_at(pool).await?;
    let sync_started_at = Utc::now();

    match since {
        None => info!("starting full sync (no prior sync recorded)"),
        Some(ts) => info!("starting incremental sync (updates and releases since {ts})"),
    }

    sync_genres(igdb, pool).await?;
    sync_platforms(igdb, pool).await?;
    sync_game_types(igdb, pool).await?;
    sync_games(igdb, pool, since).await?;

    data::set_last_games_sync_at(pool, sync_started_at).await?;
    info!("sync complete");
    Ok(())
}

async fn sync_popularity(igdb: &Igdb<'static>, pool: &PgPool) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let primitives = fetch_all_popularity(limit, |last_id| async move {
        let builder = popularity_query(last_id, limit);
        igdb.popularity_primitives(Some(&builder)).await
    })
    .await?;
    let popularity = popularity_from_igdb(primitives);

    let stored = data::count_popularity(pool).await?;
    check_popularity_replacement(popularity.len(), stored)?;
    data::replace_popularity(pool, &popularity).await?;

    info!("synced popularity of {} games", popularity.len());
    Ok(())
}

/// Builds the query for the page of popularity values that follows `last_id`.
fn popularity_query(last_id: u32, limit: Limit) -> QueryBuilder<PopularityPrimitive> {
    let filter = Condition::eq(
        &PopularityPrimitiveFields::PopularityType,
        PLAYING_POPULARITY_TYPE,
    )
    .and(Condition::gt(&PopularityPrimitiveFields::Id, last_id));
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
            Some(primitive) if is_full => last_id = primitive.id,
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

async fn sync_genres(igdb: &Igdb<'static>, pool: &PgPool) -> anyhow::Result<()> {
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
        let genres = igdb.genres(Some(&current_builder)).await?;
        let received = genres.len();

        for g in genres {
            match genre_from_igdb(g) {
                Some(genre) => {
                    if let Err(e) = data::upsert_genre(pool, &genre).await {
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

async fn sync_platforms(igdb: &Igdb<'static>, pool: &PgPool) -> anyhow::Result<()> {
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
        let platforms = igdb.platforms(Some(&current_builder)).await?;
        let received = platforms.len();

        for p in platforms {
            match platform_from_igdb(p) {
                Some(platform) => {
                    if let Err(e) = data::upsert_platform(pool, &platform).await {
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

async fn sync_game_types(igdb: &Igdb<'static>, pool: &PgPool) -> anyhow::Result<()> {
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
        let game_types = igdb.game_types(Some(&current_builder)).await?;
        let received = game_types.len();

        for gt in game_types {
            match game_type_from_igdb(gt) {
                Some(game_type) => {
                    if let Err(e) = data::upsert_game_type(pool, &game_type).await {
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
    igdb: &Igdb<'static>,
    pool: &PgPool,
    since: Option<DateTime<Utc>>,
) -> anyhow::Result<()> {
    let limit = Limit::MAX;
    let limit_u32 = u32::from(limit.get());
    let offset_delta = CONCURRENCY * limit_u32;

    let filter = games_filter(since, Utc::now());

    let base_builder = game_query()
        .filter(&filter)
        .sort_asc(&GameFields::Id)
        .limit(limit);

    let (tx, mut rx) = mpsc::channel::<Vec<IgdbGame>>(CONCURRENCY as usize);

    let mut workers = JoinSet::new();
    for worker_id in 0..CONCURRENCY {
        let igdb = igdb.clone();
        let tx = tx.clone();
        let mut offset = limit_u32 * worker_id;
        let mut builder = base_builder.clone().offset(offset);

        workers.spawn(async move {
            loop {
                match igdb.games(Some(&builder)).await {
                    Ok(games) => {
                        let received = games.len();
                        if tx.send(games).await.is_err() {
                            break;
                        }
                        if received < limit_u32 as usize {
                            break;
                        }
                        offset += offset_delta;
                        builder = builder.offset(offset);
                    }
                    Err(e) => {
                        error!("[worker {worker_id}] IGDB request failed: {e}");
                        return Err(e);
                    }
                }
            }
            Ok(())
        });
    }
    drop(tx);

    let mut total = 0usize;
    let mut skipped = 0usize;
    let mut failed_upserts = 0usize;
    while let Some(games) = rx.recv().await {
        for game in games {
            match game_from_igdb(game) {
                Some(domain_game) => {
                    if let Err(e) = data::upsert_game(pool, &domain_game).await {
                        warn!("failed to upsert game {}: {e}", domain_game.id.0);
                        failed_upserts += 1;
                        continue;
                    }
                    total += 1;
                    if total.is_multiple_of(500) {
                        debug!("synced {total} games");
                    }
                }
                None => skipped += 1,
            }
        }
    }

    info!("synced {total} games ({skipped} skipped due to missing required fields)");

    let failed_workers = count_failed_workers(workers).await;
    check_games_sync(failed_workers, failed_upserts)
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
        Some(ts) => filter.and(Condition::gt(&GameFields::UpdatedAt, ts.timestamp()).or(
            Condition::gte(&GameFields::FirstReleaseDate, ts.timestamp()),
        )),
    }
}

/// Matches the games that belong in the database: released, of a synced game type
/// and not a version of another game.
fn eligible_games_filter(now: DateTime<Utc>) -> Filter<IgdbGame> {
    Condition::lt(&GameFields::FirstReleaseDate, now.timestamp())
        .and(Condition::any_of(
            &GameFields::GameType,
            SYNCED_GAME_TYPES.iter().copied(),
        ))
        .and(Condition::is_null(&GameFields::VersionParent))
}

/// Matches the game with `id`, only if it is eligible to be synced.
fn single_game_filter(id: NonZeroU32, now: DateTime<Utc>) -> Filter<IgdbGame> {
    Condition::eq(&GameFields::Id, i64::from(id.get())).and(eligible_games_filter(now))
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
pub async fn sync_single_game(
    igdb: &Igdb<'static>,
    pool: &PgPool,
    id: NonZeroU32,
) -> anyhow::Result<()> {
    let filter = single_game_filter(id, Utc::now());
    let builder = game_query().filter(&filter);

    let mut games = igdb.games(Some(&builder)).await?;
    match games.pop() {
        Some(game) => match game_from_igdb(game) {
            Some(domain_game) => {
                data::upsert_game(pool, &domain_game).await?;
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
        id: GenreId(src.id),
        name: src.name?.into(),
    })
}

fn platform_from_igdb(src: IgdbPlatform) -> Option<Platform> {
    Some(Platform {
        id: PlatformId(src.id),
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

    fn primitive(id: u32, game_id: Option<u32>, value: Option<f64>) -> PopularityPrimitive {
        PopularityPrimitive {
            id,
            game_id: game_id.map(|id| igdb::models::GameId(NonZeroU32::new(id).unwrap())),
            popularity_type: Some(PLAYING_POPULARITY_TYPE),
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
        .map(|all| all.iter().map(|p| p.id).collect());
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
