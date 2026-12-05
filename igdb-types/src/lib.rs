use igdb_core::{Endpoint, FieldType, Operand, QueryFields, kind};
use igdb_derive::{FieldNames, SparseDebug};
use jiff::Timestamp;
use jiff::fmt::serde::timestamp::second::optional::deserialize as ts_seconds_option;
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::num::NonZeroU32;
use url::Url;
use uuid::Uuid;

/// Defines the types of IDs. An ID prints as its number, and can be compared with in
/// filters on the fields that hold it. A field can't be compared with the ID of
/// another entity, or with a plain number.
macro_rules! ids {
    ($inner:ty: $($id:ident = $entity:literal),+ $(,)?) => {
        $(
            #[doc = concat!("The ID of ", $entity, ".")]
            #[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $id(pub $inner);

            impl Debug for $id {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    write!(f, "{}", self.0)
                }
            }

            impl FieldType for $id {
                type Kind = kind::Id<$id>;
            }

            impl Operand<kind::Id<$id>> for $id {
                fn push_to(self, query: &mut String) {
                    query.push_str(&self.0.to_string());
                }
            }
        )+
    };
}

// These wrap a non-zero number. A 0 from the API fails the whole response, which the
// other types avoid.
ids!(NonZeroU32:
    GameId = "a game",
    AgeRatingId = "an age rating",
    AlterNativeNameId = "an alternative name",
);

ids!(u32:
    ArtworkId = "an artwork",
    CollectionId = "a collection",
    CoverId = "a cover",
    ExternalGameId = "an external game",
    FranchiseId = "a franchise",
    GameEngineId = "a game engine",
    GameLocalizationId = "a game localization",
    GameModeId = "a game mode",
    GameStatusId = "a game status",
    GameTypeId = "a game type",
    GenreId = "a genre",
    InvolvedCompanyId = "an involved company",
    KeywordId = "a keyword",
    LanguageSupportId = "a language support",
    MultiplayerModeId = "a multiplayer mode",
    PlatformId = "a platform",
    PlayerPerspectiveId = "a player perspective",
    PopularityPrimitiveId = "a popularity primitive",
    PopularityTypeId = "a popularity type",
    ReleaseDateId = "a release date",
    ScreenshotId = "a screenshot",
    ThemeId = "a theme",
    VideoId = "a game video",
    WebsiteId = "a website",
);

impl GameTypeId {
    /// A game that is not an add-on to another.
    pub const MAIN_GAME: Self = Self(0);
    /// An expansion that can be played without the game it expands.
    pub const STANDALONE_EXPANSION: Self = Self(4);
    pub const REMAKE: Self = Self(8);
    pub const REMASTER: Self = Self(9);
}

impl PopularityTypeId {
    /// "Playing": additions to users' "Playing" lists.
    pub const PLAYING: Self = Self(3);
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(untagged)]
pub enum CoverRef {
    Id(CoverId),
    Expanded {
        id: CoverId,
        #[serde(skip_serializing_if = "Option::is_none")]
        image_id: Option<Box<str>>,
    },
}

impl FieldType for CoverRef {
    type Kind = kind::Id<CoverId>;
}

#[derive(Serialize, Deserialize, FieldNames, SparseDebug)]
pub struct Game {
    pub id: GameId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub age_ratings: Vec<AgeRatingId>,
    /// Rating based on external critic scores
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aggregated_rating: Option<f64>,
    /// Number of external critic scores
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aggregated_rating_count: Option<u32>,
    /// AlternativeNames/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternative_names: Vec<AlterNativeNameId>,
    /// Artwork/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artworks: Vec<ArtworkId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundles: Vec<GameId>,
    /// GameType/properties/id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_type: Option<GameTypeId>,
    /// Collection/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<CollectionId>,
    /// Cover/properties/id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<CoverRef>,
    /// Date this was initially added to the IGDB database
    #[serde(
        default,
        deserialize_with = "ts_seconds_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub created_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dlcs: Vec<GameId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expanded_games: Vec<GameId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expansions: Vec<GameId>,
    /// ExternalGame/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_games: Vec<ExternalGameId>,
    /// The first release date for this game
    #[serde(
        default,
        deserialize_with = "ts_seconds_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_release_date: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forks: Vec<GameId>,
    /// The main franchise
    ///
    /// Franchise/properties/id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub franchise: Option<FranchiseId>,
    /// Other franchises the game belongs to
    ///
    /// Franchise/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub franchises: Vec<FranchiseId>,
    /// The game engine used in this game
    ///
    /// GameEngine/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_engines: Vec<GameEngineId>,
    /// Supported game localizations for this game. A region can have at most one game localization for a given game
    ///
    /// GameLocalization/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_localizations: Vec<GameLocalizationId>,
    /// Modes of gameplay
    ///
    /// GameMode/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_modes: Vec<GameModeId>,
    /// Genres of the game
    ///
    /// Genre/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<GenreId>,
    /// Number of follows a game gets before release
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hypes: Option<u32>,
    /// Company/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub involved_companies: Vec<InvolvedCompanyId>,
    /// Keyword/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<KeywordId>,
    /// LanguageSupport/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_supports: Vec<LanguageSupportId>,
    /// MultiplayerMode/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multiplayer_modes: Vec<MultiplayerModeId>,
    /// The name of the game
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Box<str>>,
    /// If a DLC, expansion, or part of a bundle, this is the main game or bundle
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_game: Option<GameId>,
    /// Platforms this game was released on
    ///
    /// Platform/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<PlatformId>,
    /// The main perspective of the player
    ///
    /// PlayerPerspectives/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub player_perspectives: Vec<PlayerPerspectiveId>,
    /// Ports of this game
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<GameId>,
    /// Average IGDB user ratings
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
    /// Total number of IGDB user ratings
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_count: Option<u32>,
    /// Release dates of this game
    ///
    /// ReleaseDate/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub release_dates: Vec<ReleaseDateId>,
    /// Remakes of this game
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remakes: Vec<GameId>,
    /// Remasters of this game
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remasters: Vec<GameId>,
    /// Screenshots of this game
    ///
    /// Screenshots/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<ScreenshotId>,
    /// Similar games
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub similar_games: Vec<GameId>,
    /// A url-safe, unique, lower-case version of the name
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<Box<str>>,
    /// Standalone expansions of this game
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standalone_expansions: Vec<GameId>,
    /// GameStatus/properties/id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_status: Option<GameStatusId>,
    /// A short description of a games story
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storyline: Option<Box<str>>,
    /// A description of the game
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Box<str>>,
    /// Related entities in the IGDB database
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<u32>,
    /// Themes of the game
    ///
    /// Theme/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<ThemeId>,
    /// Average rating based on both IGDB user and external critic scores
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_rating: Option<f64>,
    /// Total number of user and external critic scores
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_rating_count: Option<u32>,
    /// The last date this entry was updated in the IGDB database
    #[serde(
        default,
        deserialize_with = "ts_seconds_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub updated_at: Option<Timestamp>,
    /// The website address (URL) of the item
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sparse_debug(as_str)]
    pub url: Option<Url>,
    /// If a version, this is the main game
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_parent: Option<GameId>,
    /// Title of this version (i.e., Gold edition)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_title: Option<Box<str>>,
    /// Videos of this game
    ///
    /// GameVideo/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub videos: Vec<VideoId>,
    /// Websites associated with this game
    ///
    /// Website/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub websites: Vec<WebsiteId>,
    /// Hash of the object
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<Uuid>,
}

impl QueryFields for Game {
    type Field = GameFields;

    fn core_fields() -> &'static [Self::Field] {
        static FIELDS: &[GameFields] = &[
            GameFields::Name,
            GameFields::Slug,
            GameFields::Url,
            GameFields::CreatedAt,
            GameFields::UpdatedAt,
            GameFields::Checksum,
        ];
        FIELDS
    }
}

impl Endpoint for Game {
    const PATH: &'static str = "games";
}

#[derive(Serialize, Deserialize, FieldNames, SparseDebug)]
pub struct Genre {
    pub id: GenreId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<Uuid>,
}

impl QueryFields for Genre {
    type Field = GenreFields;

    fn core_fields() -> &'static [GenreFields] {
        static FIELDS: &[GenreFields] = &[GenreFields::Name, GenreFields::Checksum];
        FIELDS
    }
}

impl Endpoint for Genre {
    const PATH: &'static str = "genres";
}

/// A series of games, such as the main Pokémon games. A franchise is a broader
/// grouping.
#[derive(Serialize, Deserialize, FieldNames, SparseDebug)]
pub struct Collection {
    pub id: CollectionId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Box<str>>,
    /// A url-safe, unique, lower-case version of the name
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<Box<str>>,
    /// The games in the collection, including ones the service doesn't store
    ///
    /// Game/properties/id
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<GameId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<Uuid>,
    /// The last date this entry was updated in the IGDB database
    #[serde(
        default,
        deserialize_with = "ts_seconds_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub updated_at: Option<Timestamp>,
}

impl QueryFields for Collection {
    type Field = CollectionFields;

    fn core_fields() -> &'static [CollectionFields] {
        static FIELDS: &[CollectionFields] = &[
            CollectionFields::Name,
            CollectionFields::Slug,
            CollectionFields::Games,
            CollectionFields::Checksum,
            CollectionFields::UpdatedAt,
        ];
        FIELDS
    }
}

impl Endpoint for Collection {
    const PATH: &'static str = "collections";
}

#[derive(Serialize, Deserialize, FieldNames, SparseDebug)]
pub struct Platform {
    pub id: PlatformId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<Uuid>,
}

impl QueryFields for Platform {
    type Field = PlatformFields;

    fn core_fields() -> &'static [PlatformFields] {
        static FIELDS: &[PlatformFields] = &[PlatformFields::Name, PlatformFields::Checksum];
        FIELDS
    }
}

impl Endpoint for Platform {
    const PATH: &'static str = "platforms";
}

/// A single popularity value of a game (an IGDB `PopScore` primitive).
#[derive(Serialize, Deserialize, FieldNames, SparseDebug)]
pub struct PopularityPrimitive {
    pub id: PopularityPrimitiveId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_id: Option<GameId>,
    /// ID of the popularity type, which says what `value` measures
    #[serde(skip_serializing_if = "Option::is_none")]
    pub popularity_type: Option<PopularityTypeId>,
    /// Only comparable between values of the same popularity type
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(
        default,
        deserialize_with = "ts_seconds_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub calculated_at: Option<Timestamp>,
}

impl QueryFields for PopularityPrimitive {
    type Field = PopularityPrimitiveFields;

    fn core_fields() -> &'static [PopularityPrimitiveFields] {
        static FIELDS: &[PopularityPrimitiveFields] = &[
            PopularityPrimitiveFields::GameId,
            PopularityPrimitiveFields::PopularityType,
            PopularityPrimitiveFields::Value,
            PopularityPrimitiveFields::CalculatedAt,
        ];
        FIELDS
    }
}

impl Endpoint for PopularityPrimitive {
    const PATH: &'static str = "popularity_primitives";
}

#[derive(Serialize, Deserialize, FieldNames, SparseDebug)]
pub struct GameType {
    pub id: GameTypeId,
    #[serde(rename = "type")]
    pub r#type: Option<String>,
    #[serde(default, deserialize_with = "ts_seconds_option")]
    pub created_at: Option<Timestamp>,
    #[serde(default, deserialize_with = "ts_seconds_option")]
    pub updated_at: Option<Timestamp>,
    pub checksum: Option<Uuid>,
}

impl QueryFields for GameType {
    type Field = GameTypeFields;

    fn core_fields() -> &'static [GameTypeFields] {
        static FIELDS: &[GameTypeFields] = &[
            GameTypeFields::Type,
            GameTypeFields::CreatedAt,
            GameTypeFields::UpdatedAt,
            GameTypeFields::Checksum,
        ];
        FIELDS
    }
}

impl Endpoint for GameType {
    const PATH: &'static str = "game_types";
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;

    /// The `Debug` output of the model that `json` decodes to.
    fn debug<M: DeserializeOwned + Debug>(json: &str) -> String {
        format!("{:?}", serde_json::from_str::<M>(json).unwrap())
    }

    #[test]
    fn timestamps_are_decoded_from_unix_seconds() {
        let created_at = |json| serde_json::from_str::<Game>(json).unwrap().created_at;

        assert_eq!(created_at(r#"{"id": 7}"#), None);
        assert_eq!(created_at(r#"{"id": 7, "created_at": null}"#), None);
        assert_eq!(
            created_at(r#"{"id": 7, "created_at": -362793600}"#),
            Some(Timestamp::from_second(-362_793_600).unwrap())
        );
    }

    #[test]
    fn timestamps_that_are_not_unix_seconds_are_rejected() {
        for json in [
            r#"{"id": 7, "created_at": "1970-01-01T00:00:00Z"}"#,
            r#"{"id": 7, "created_at": 9223372036854775807}"#,
        ] {
            assert!(serde_json::from_str::<Game>(json).is_err(), "{json}");
        }
    }

    #[test]
    fn debug_leaves_out_the_fields_without_a_value() {
        assert_eq!(debug::<Game>(r#"{"id": 7}"#), "Game { id: 7 }");
        assert_eq!(debug::<Genre>(r#"{"id": 7}"#), "Genre { id: 7 }");
        assert_eq!(debug::<Platform>(r#"{"id": 7}"#), "Platform { id: 7 }");
        assert_eq!(
            debug::<PopularityPrimitive>(r#"{"id": 7}"#),
            "PopularityPrimitive { id: 7 }"
        );
        assert_eq!(debug::<GameType>(r#"{"id": 7}"#), "GameType { id: 7 }");
    }

    #[test]
    fn debug_shows_the_fields_with_a_value() {
        assert_eq!(
            debug::<Genre>(r#"{"id": 7, "name": "Shooter"}"#),
            r#"Genre { id: 7, name: "Shooter" }"#
        );
        assert_eq!(
            debug::<GameType>(r#"{"id": 1, "type": "Main Game", "created_at": 0}"#),
            r#"GameType { id: 1, type: "Main Game", created_at: 1970-01-01T00:00:00Z }"#
        );
        assert_eq!(
            debug::<PopularityPrimitive>(r#"{"id": 7, "popularity_type": 3, "value": 0.5}"#),
            "PopularityPrimitive { id: 7, popularity_type: 3, value: 0.5 }"
        );
    }

    #[test]
    fn debug_of_a_game_shows_lists_and_prints_the_url_as_text() {
        let json = r#"{"id": 7, "name": "Doom", "genres": [5, 12], "themes": [],
            "url": "https://www.igdb.com/games/doom", "rating": 0.0}"#;
        assert_eq!(
            debug::<Game>(json),
            r#"Game { id: 7, genres: [5, 12], name: "Doom", rating: 0.0, url: "https://www.igdb.com/games/doom" }"#
        );
    }
}
