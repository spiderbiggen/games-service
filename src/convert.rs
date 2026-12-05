use domain::{Game, GameId, GameType, GameTypeId, Genre, GenreId, Platform, PlatformId};
use igdb::models;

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
    let kind = GameTypeId(src.game_type?.0);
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
        id: GameId(src.id.0),
        kind,
        slug,
        name,
        summary,
        cover_image_id,
        genre_ids,
        platform_ids,
        game_mode_ids: src.game_modes.into_iter().map(|id| id.0).collect(),
        theme_ids: src.themes.into_iter().map(|id| id.0).collect(),
        first_release_date,
        total_rating: src.total_rating,
        total_rating_count: src.total_rating_count,
        created_at,
        updated_at,
    })
}

/// Converts an IGDB genre. Returns `None` if the `name` field is missing.
pub fn genre_from_igdb(src: models::Genre) -> Option<Genre> {
    Some(Genre {
        id: GenreId(src.id.0),
        name: src.name?.into(),
    })
}

/// Converts an IGDB platform. Returns `None` if the `name` field is missing.
pub fn platform_from_igdb(src: models::Platform) -> Option<Platform> {
    Some(Platform {
        id: PlatformId(src.id.0),
        name: src.name?.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn igdb_game(extra: Value) -> models::Game {
        let mut game = json!({
            "id": 1,
            "game_type": 0,
            "name": "Name",
            "slug": "name",
            "first_release_date": 100,
            "created_at": 100,
            "updated_at": 100,
        });
        let Value::Object(extra) = extra else {
            panic!("extra fields must be an object");
        };
        game.as_object_mut().unwrap().extend(extra);
        serde_json::from_value(game).unwrap()
    }

    #[test]
    fn game_modes_and_themes_are_converted() {
        let game =
            game_from_igdb(igdb_game(json!({"game_modes": [1, 2], "themes": [42]}))).unwrap();
        assert_eq!(game.game_mode_ids, [1, 2]);
        assert_eq!(game.theme_ids, [42]);
    }

    #[test]
    fn missing_game_modes_and_themes_are_empty() {
        let game = game_from_igdb(igdb_game(json!({}))).unwrap();
        assert_eq!(game.game_mode_ids, [] as [u32; 0]);
        assert_eq!(game.theme_ids, [] as [u32; 0]);
    }

    /// Guards the API response against accidental changes.
    #[test]
    fn serialized_game_has_the_public_fields_only() {
        let game = game_from_igdb(igdb_game(json!({
            "game_modes": [2],
            "themes": [42],
            "genres": [12],
            "platforms": [6],
            "summary": "A summary",
            "total_rating": 80.5,
            "total_rating_count": 12,
        })))
        .unwrap();

        let serialized = serde_json::to_value(game).unwrap();

        let mut keys: Vec<&str> = serialized
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "created_at",
                "first_release_date",
                "genre_ids",
                "id",
                "kind",
                "name",
                "platform_ids",
                "slug",
                "summary",
                "total_rating",
                "total_rating_count",
                "updated_at",
            ]
        );
    }

    #[test]
    fn serialized_game_timestamps_are_rfc3339_in_utc() {
        let game = game_from_igdb(igdb_game(json!({
            "first_release_date": -362_793_600,
            "created_at": 0,
            "updated_at": 1_431_993_600,
        })))
        .unwrap();

        let serialized = serde_json::to_value(game).unwrap();

        assert_eq!(serialized["first_release_date"], "1958-07-04T00:00:00Z");
        assert_eq!(serialized["created_at"], "1970-01-01T00:00:00Z");
        assert_eq!(serialized["updated_at"], "2015-05-19T00:00:00Z");
    }

    #[test]
    fn serialized_game_leaves_out_fields_without_a_value() {
        let game = game_from_igdb(igdb_game(json!({}))).unwrap();

        let serialized = serde_json::to_value(game).unwrap();

        let object = serialized.as_object().unwrap();
        for key in [
            "summary",
            "cover_image_id",
            "total_rating",
            "total_rating_count",
            "genre_ids",
            "platform_ids",
        ] {
            assert!(!object.contains_key(key), "{key} should be left out");
        }
    }
}
