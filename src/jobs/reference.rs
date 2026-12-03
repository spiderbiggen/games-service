//! Game types, genres and platforms, which are small and fetched in full on every run.

use crate::convert::{game_type_from_igdb, genre_from_igdb, platform_from_igdb};
use crate::retry;
use data::PgPool;
use igdb::models::{
    GameType as IgdbGameType, GameTypeFields, Genre as IgdbGenre, GenreFields,
    Platform as IgdbPlatform, PlatformFields,
};
use igdb::{Igdb, Limit, QueryBuilder, QueryFields};
use tracing::{info, warn};

pub(super) async fn sync_genres(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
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

pub(super) async fn sync_platforms(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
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

pub(super) async fn sync_game_types(igdb: &Igdb, pool: &PgPool) -> anyhow::Result<()> {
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
