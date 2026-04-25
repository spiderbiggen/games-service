use domain::{Game, GameId, GameType, GameTypeId};
use igdb::models;
use std::num::NonZeroU32;

/// Converts an IGDB [`igdb::models::GameType`] into a [`domain::GameType`].
/// Returns `None` if the `name` field is missing.
pub fn game_type_from_igdb(src: models::GameType) -> Option<GameType> {
    Some(GameType {
        id: GameTypeId(src.id.0),
        name: src.r#type?,
    })
}

/// Converts an IGDB [`igdb::models::Game`] into a [`domain::Game`].
/// Returns `None` if any required field (`name`, `slug`, `game_type`, `first_release_date`,
/// `created_at`, `updated_at`) is missing.
pub fn game_from_igdb(src: models::Game) -> Option<Game> {
    let id = NonZeroU32::new(src.id.0.get())?;
    let kind = GameTypeId(src.game_type?);
    let name: String = src.name?.into();
    let slug: String = src.slug?.into();
    let first_release_date = src.first_release_date?;
    let created_at = src.created_at?;
    let updated_at = src.updated_at?;
    let summary: Option<String> = src.summary.map(Into::into);
    // cover is still Option<u32> in igdb-types, so image_id is not yet available
    let cover_image_id: Option<String> = None;
    let genre_ids: Vec<u32> = src.genres.into_iter().map(|g| g.0).collect();
    let platform_ids: Vec<u32> = src.platforms.into_iter().map(|p| p.0).collect();

    Some(Game {
        id: GameId(id),
        kind,
        slug,
        name,
        summary,
        cover_image_id,
        genre_ids,
        platform_ids,
        first_release_date,
        total_rating: src.total_rating,
        total_rating_count: src.total_rating_count,
        created_at,
        updated_at,
    })
}
