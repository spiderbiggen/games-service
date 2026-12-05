//! When the sync runs, and in which order.

use super::{collections, games, popularity, reference};
use crate::state::AppState;
use data::PgPool;
use igdb::Igdb;
use jiff::Timestamp;
use std::time::Duration;
use tracing::{error, info};

/// Syncs from IGDB in the background: now, and again `interval` after each run.
pub fn spawn_sync(state: &AppState, interval: Duration) {
    let (igdb, pool) = (state.igdb.clone(), state.pool.clone());
    tracing::info!("starting initial sync");
    tokio::spawn(async move {
        loop {
            match run_sync(&igdb, &pool).await {
                Ok(..) => tracing::info!("sync completed successfully"),
                Err(e) => tracing::error!("sync failed: {e}"),
            }
            tokio::time::sleep(interval).await;
        }
    });
}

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
    if let Err(e) = popularity::sync_popularity(igdb, pool).await {
        error!("popularity sync failed, keeping the previous values: {e}");
    }
    if let Err(e) = collections::sync_collections(igdb, pool).await {
        error!("collection sync failed, keeping the previous collections: {e}");
    }

    let since = data::sync_state::last_games_sync_at(pool).await?;
    let sync_started_at = Timestamp::now();

    match since {
        None => info!("starting full sync (no prior sync recorded)"),
        Some(ts) => info!("starting incremental sync (updates and releases since {ts})"),
    }

    reference::sync_genres(igdb, pool).await?;
    reference::sync_platforms(igdb, pool).await?;
    reference::sync_game_types(igdb, pool).await?;
    games::sync_games(igdb, pool, since).await?;

    data::sync_state::set_last_games_sync_at(pool, sync_started_at).await?;
    info!("sync complete");
    Ok(())
}
