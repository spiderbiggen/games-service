use crate::convert::{game_from_igdb, game_type_from_igdb};
use chrono::{DateTime, Utc};
use data::PgPool;
use domain::{Genre, GenreId, Platform, PlatformId};
use igdb::filter::Condition;
use igdb::models::{
    Game as IgdbGame, GameFields, GameType as IgdbGameType, GameTypeFields, Genre as IgdbGenre,
    GenreFields, Platform as IgdbPlatform, PlatformFields,
};
use igdb::{Filter, Igdb, Limit, QueryBuilder, QueryFields};
use std::num::NonZeroU32;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tracing::{debug, error, info, warn};

const CONCURRENCY: u32 = 4;
/// Main Game (0), Standalone Expansion (4), Remake (8), Remaster (9)
const SYNCED_GAME_TYPES: [u32; 4] = [0, 4, 8, 9];

/// Syncs game types, genres, platforms, and games from IGDB into the local database.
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

    let base_builder = QueryBuilder::<IgdbGame>::new()
        .fields(IgdbGame::core_fields())
        .fields(&[
            GameFields::Summary,
            GameFields::Cover,
            GameFields::Genres,
            GameFields::Platforms,
            GameFields::FirstReleaseDate,
            GameFields::GameType,
            GameFields::TotalRating,
            GameFields::TotalRatingCount,
        ])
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
    let builder = QueryBuilder::<IgdbGame>::new()
        .fields(IgdbGame::core_fields())
        .fields(&[
            GameFields::Summary,
            GameFields::Cover,
            GameFields::Genres,
            GameFields::Platforms,
            GameFields::FirstReleaseDate,
            GameFields::GameType,
            GameFields::TotalRating,
            GameFields::TotalRatingCount,
        ])
        .filter(&filter);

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
